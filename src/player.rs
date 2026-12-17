use crate::hotkeys::Action;
use std::collections::VecDeque;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, IDispatch,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::core::{Interface, Result as ComResult};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Controls::{STATE_SYSTEM_INVISIBLE, STATE_SYSTEM_UNAVAILABLE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

pub struct Player {
    pub pid: u32,
    pub process: OwnedHandle,
}

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, &mut pid);
    }
    pid
}

fn main_windows() -> impl Iterator<Item = HWND> {
    let mut previous = null_mut();
    std::iter::from_fn(move || {
        previous = unsafe { FindWindowExW(null_mut(), previous, w!("Chrome_WidgetWin_1"), null()) };
        (!previous.is_null()).then_some(previous)
    })
}

impl Player {
    pub fn find() -> Option<Self> {
        let mut path = [0u16; 1024];
        for window in main_windows() {
            let pid = owner(window);
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                )
            };
            if handle.is_null() {
                continue;
            }
            let process = unsafe { OwnedHandle::from_raw_handle(handle) };
            let mut size = path.len() as u32;
            if unsafe {
                QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut size)
            } == 0
            {
                continue;
            }
            let name = path[..size as usize]
                .rsplit(|&ch| ch == b'\\' as u16)
                .next()?;
            if [
                w!("Яндекс Музыка.exe"),
                w!("Yandex Music.exe"),
                w!("YandexMusic.exe"),
            ]
            .into_iter()
            .any(|exe| unsafe {
                CompareStringOrdinal(name.as_ptr(), name.len() as i32, exe, -1, 1) == CSTR_EQUAL
            }) {
                return Some(Self { pid, process });
            }
        }
        None
    }
}

struct Renderers {
    pid: u32,
    windows: Vec<HWND>,
}

unsafe extern "system" fn collect_top(window: HWND, data: LPARAM) -> i32 {
    if owner(window) == unsafe { (*(data as *const Renderers)).pid } {
        unsafe {
            EnumChildWindows(window, Some(collect_child), data);
        }
    }
    1
}

unsafe extern "system" fn collect_child(window: HWND, data: LPARAM) -> i32 {
    let renderers = unsafe { &mut *(data as *mut Renderers) };
    if owner(window) == renderers.pid {
        let mut class = [0u16; 64];
        let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
        if class[..length as usize]
            .iter()
            .copied()
            .eq("Chrome_RenderWidgetHostHWND".encode_utf16())
        {
            renderers.windows.push(window);
        }
    }
    1
}

fn renderers(pid: u32) -> Vec<HWND> {
    let mut result = Renderers {
        pid,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(collect_top), (&mut result as *mut Renderers) as isize);
    }
    result.windows
}

struct Apartment;

impl Apartment {
    fn enter() -> ComResult<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn client(window: HWND) -> Option<IAccessible> {
    let mut ptr = null_mut();
    unsafe {
        AccessibleObjectFromWindow(
            windows::Win32::Foundation::HWND(window),
            OBJID_CLIENT as u32,
            &IAccessible::IID,
            &mut ptr,
        )
        .ok()?;
        (!ptr.is_null()).then(|| IAccessible::from_raw(ptr))
    }
}

fn refresh(pid: u32) -> Option<Vec<HWND>> {
    let main = main_windows().find(|&hwnd| owner(hwnd) == pid)?;
    let child = VARIANT::from(0i32);
    if let Some(node) = client(main) {
        unsafe {
            let _ = node.get_accState(&child);
        }
    }
    let windows = renderers(pid);
    for &window in &windows {
        if let Some(node) = client(window) {
            let (mut x, mut y, mut width, mut height) = (0, 0, 0, 0);
            unsafe {
                let _ = node.get_accState(&child);
                if node
                    .accLocation(&mut x, &mut y, &mut width, &mut height, &child)
                    .is_ok()
                {
                    let _ = node.accHitTest(x.saturating_add(1), y.saturating_add(1));
                }
            }
        }
    }
    Some(windows)
}

fn walk(root: IAccessible, limit: usize, mut visit: impl FnMut(&IAccessible, u32) -> bool) {
    let child = VARIANT::from(0i32);
    let mut queue = VecDeque::from([root]);
    let mut values: Vec<VARIANT> = Vec::new();
    for _ in 0..limit {
        let Some(node) = queue.pop_front() else {
            break;
        };
        let Ok(value) = (unsafe { node.get_accRole(&child) }) else {
            continue;
        };
        let Ok(role) = i32::try_from(&value) else {
            continue;
        };
        if visit(&node, role as u32) {
            return;
        }
        if !matches!(
            role as u32,
            ROLE_SYSTEM_DOCUMENT
                | ROLE_SYSTEM_PANE
                | ROLE_SYSTEM_GROUPING
                | ROLE_SYSTEM_CLIENT
                | ROLE_SYSTEM_PROPERTYPAGE
                | ROLE_SYSTEM_TOOLBAR
        ) {
            continue;
        }
        let count = unsafe { node.accChildCount() }
            .unwrap_or_default()
            .clamp(0, 64) as usize;
        if count == 0 {
            continue;
        }
        values.clear();
        values.resize_with(count, VARIANT::default);
        let mut read = 0;
        if unsafe { AccessibleChildren(&node, 0, &mut values, &mut read) }.is_err() {
            continue;
        }
        for item in values.iter().take(read as usize).rev() {
            if let Ok(child) = IDispatch::try_from(item).and_then(|d| d.cast::<IAccessible>()) {
                queue.push_back(child);
            }
        }
    }
}

fn command_for(name: &str) -> Option<Action> {
    match name {
        "Нравится" | "Like" | "Ұнайды" | "Yoqadi" => Some(Action::Like),
        "Не нравится" | "I don't like it" | "Ұнамайды" | "Yoqmaydi" => {
            Some(Action::Dislike)
        }
        "Предыдущая песня"
        | "Предыдущий трек"
        | "Previous song"
        | "Previous track"
        | "Алдыңғы ән"
        | "Avvalgi tarona" => Some(Action::Previous),
        "Следующая песня"
        | "Следующий трек"
        | "Next song"
        | "Next track"
        | "Келесі ән"
        | "Keyingi tarona" => Some(Action::Next),
        _ => None,
    }
}

fn name(node: &IAccessible) -> String {
    unsafe { node.get_accName(&VARIANT::from(0i32)) }
        .unwrap_or_default()
        .to_string()
}

type Buttons = [Option<IAccessible>; 4];

fn controls(pid: u32, windows: Vec<HWND>) -> Option<Buttons> {
    for window in windows {
        if owner(window) != pid {
            continue;
        }
        let Some(root) = client(window) else {
            continue;
        };
        let mut buttons: Buttons = Default::default();
        walk(root, 650, |node, role| {
            if !matches!(role, ROLE_SYSTEM_PANE | ROLE_SYSTEM_GROUPING)
                || !matches!(name(node).as_str(), "Плеер" | "Player" | "Pleyer")
            {
                return false;
            }
            walk(node.clone(), 180, |button, role| {
                if matches!(role, ROLE_SYSTEM_PUSHBUTTON | ROLE_SYSTEM_CHECKBUTTON)
                    && let Some(action) = command_for(&name(button))
                {
                    buttons[action as usize].get_or_insert_with(|| button.clone());
                }
                buttons.iter().all(Option::is_some)
            });
            buttons.iter().any(Option::is_some)
        });
        if buttons.iter().any(Option::is_some) {
            return Some(buttons);
        }
    }
    None
}

fn available(node: &IAccessible) -> ComResult<bool> {
    let child = VARIANT::from(0i32);
    let state = i32::try_from(&unsafe { node.get_accState(&child)? })? as u32;
    Ok(state & (STATE_SYSTEM_UNAVAILABLE | STATE_SYSTEM_INVISIBLE) == 0)
}

pub const UNAVAILABLE: &str = "Эта команда сейчас недоступна в плеере Яндекс Музыки.";
pub const TIMEOUT: &str = "Плеер долго не отвечает. Проверьте Яндекс Музыку.";
const NOT_FOUND: &str = "Не удалось найти кнопки плеера. Включите трек в Яндекс Музыке.";
const FAILED: &str = "Плеер не ответил. Проверьте трек в Яндекс Музыке.";

pub fn send(pid: u32, action: Action, cancelled: &AtomicBool) -> Result<(), &'static str> {
    let _apartment = Apartment::enter().map_err(|_| FAILED)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    for wait in [16, 40, 80, 120, 160, 200, 250, 300, 360, 400] {
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        let windows = refresh(pid).ok_or(NOT_FOUND)?;
        thread::sleep(Duration::from_millis(wait));
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        let Some(buttons) = controls(pid, windows) else {
            continue;
        };
        let Some(node) = &buttons[action as usize] else {
            return Err(UNAVAILABLE);
        };
        match available(node) {
            Ok(false) => return Err(UNAVAILABLE),
            Err(_) => continue,
            Ok(true) => {}
        }
        let child = VARIANT::from(0i32);
        if !unsafe { node.get_accDefaultAction(&child) }.is_ok_and(|value| !value.is_empty()) {
            continue;
        }
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        return unsafe { node.accDoDefaultAction(&child) }.map_err(|_| FAILED);
    }
    Err(NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_only() {
        assert_eq!(command_for("Не нравится"), Some(Action::Dislike));
        assert_eq!(command_for("Next song"), Some(Action::Next));
        assert_eq!(command_for("Нравится в плейлисте"), None);
    }

    #[test]
    #[ignore = "Requires a running Yandex Music desktop player"]
    fn probe() {
        let _apartment = Apartment::enter().unwrap();
        let music = Player::find().expect("Yandex Music not found");
        for _ in 0..10 {
            let windows = refresh(music.pid).expect("Player window disappeared");
            thread::sleep(Duration::from_millis(180));
            if let Some(buttons) = controls(music.pid, windows) {
                for action in Action::ALL {
                    let button = buttons[action as usize].as_ref().expect("Missing button");
                    println!("{} available={}", name(button), available(button).unwrap());
                }
                return;
            }
        }
        panic!("No accessible player");
    }
}
