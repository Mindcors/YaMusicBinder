use crate::hotkeys::{Action, ActionMap};
use std::collections::VecDeque;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IDispatch,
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

fn actions_for(role: u32, name: &str) -> &'static [Action] {
    use Action::*;
    if role == ROLE_SYSTEM_SLIDER {
        return match name {
            "Управление громкостью"
            | "Manage volume"
            | "Volume"
            | "Дауыс деңгейін басқару"
            | "Tovush balandligini boshqarish" => &[VolumeUp, VolumeDown],
            "Управление таймкодом"
            | "Manage time code"
            | "Таймкодты басқару"
            | "Taymkod bilan boshqarish" => &[SeekBackward, SeekForward],
            _ => &[],
        };
    }
    if !matches!(role, ROLE_SYSTEM_PUSHBUTTON | ROLE_SYSTEM_CHECKBUTTON) {
        return &[];
    }
    match name {
        "Нравится" | "Like" | "Ұнайды" | "Yoqadi" => &[Like],
        "Не нравится" | "I don't like it" | "Ұнамайды" | "Yoqmaydi" => &[Dislike],
        "Предыдущая песня"
        | "Предыдущий трек"
        | "Previous song"
        | "Previous track"
        | "Алдыңғы ән"
        | "Avvalgi tarona" => &[Previous],
        "Следующая песня"
        | "Следующий трек"
        | "Next song"
        | "Next track"
        | "Келесі ән"
        | "Keyingi tarona" => &[Next],
        "Воспроизведение"
        | "Воспроизвести"
        | "Пауза"
        | "Playback"
        | "Play"
        | "Pause"
        | "Ойнату"
        | "Үзіліс"
        | "Ijro"
        | "Pauza" => &[PlayPause],
        "Выключить звук"
        | "Включить звук"
        | "Turn off sound"
        | "Turn on sound"
        | "Mute"
        | "Unmute"
        | "Дыбысты өшіру"
        | "Дыбысты қосу"
        | "Tovushni o‘chirish"
        | "Tovushni yoqish" => &[Mute],
        "В случайном порядке"
        | "Перемешать"
        | "Shuffle"
        | "Кездейсоқ тәртіпте"
        | "Tasodifiy tartibda" => &[Shuffle],
        "Повтор"
        | "Повторять"
        | "Повтор списка воспроизведения"
        | "Повтор трека"
        | "Repeat"
        | "Repeat playlist"
        | "Repeat track"
        | "Қайталау"
        | "Ойнату тізімінің қайталануы"
        | "Тректің қайталануы"
        | "Takror"
        | "Takrorlash"
        | "Pleylistni takroran ijro etish"
        | "Trek takrorlanishi" => &[Repeat],
        _ => &[],
    }
}

fn name(node: &IAccessible) -> String {
    unsafe { node.get_accName(&VARIANT::from(0i32)) }
        .unwrap_or_default()
        .to_string()
}

type Controls = ActionMap<Option<IAccessible>>;

fn controls(pid: u32, windows: Vec<HWND>, target: Option<Action>) -> Option<Controls> {
    for window in windows {
        if owner(window) != pid {
            continue;
        }
        let Some(root) = client(window) else {
            continue;
        };
        let mut controls: Controls = Default::default();
        walk(root, 650, |node, role| {
            if !matches!(role, ROLE_SYSTEM_PANE | ROLE_SYSTEM_GROUPING)
                || !matches!(name(node).as_str(), "Плеер" | "Player" | "Pleyer")
            {
                return false;
            }
            walk(node.clone(), 180, |control, role| {
                if matches!(
                    role,
                    ROLE_SYSTEM_PUSHBUTTON | ROLE_SYSTEM_CHECKBUTTON | ROLE_SYSTEM_SLIDER
                ) {
                    for &action in actions_for(role, &name(control)) {
                        controls[action as usize].get_or_insert_with(|| control.clone());
                    }
                }
                target.map_or_else(
                    || controls.iter().all(Option::is_some),
                    |action| controls[action as usize].is_some(),
                )
            });
            controls.iter().any(Option::is_some)
        });
        if controls.iter().any(Option::is_some) {
            return Some(controls);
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

fn slider(node: &IAccessible) -> ComResult<IUIAutomationRangeValuePattern> {
    unsafe {
        let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        client
            .ElementFromIAccessible(node, 0)?
            .GetCurrentPatternAs(UIA_RangeValuePatternId)
    }
}

fn adjusted_value(action: Action, value: f64, min: f64, max: f64) -> Option<f64> {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() || min >= max {
        return None;
    }
    let step = match action {
        Action::VolumeUp => (max - min) / 20.,
        Action::VolumeDown => -(max - min) / 20.,
        Action::SeekForward => 10.,
        Action::SeekBackward => -10.,
        _ => return None,
    };
    Some((value + step).clamp(min, max))
}

fn adjustment(node: &IAccessible, action: Action) -> ComResult<Option<(f64, f64)>> {
    let range = slider(node)?;
    unsafe {
        if range.CurrentIsReadOnly()?.as_bool() {
            return Ok(None);
        }
        let current = range.CurrentValue()?;
        let min = range.CurrentMinimum()?;
        let max = range.CurrentMaximum()?;
        Ok(adjusted_value(action, current, min, max).map(|next| (current, next)))
    }
}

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
        let Some(controls) = controls(pid, windows, Some(action)) else {
            continue;
        };
        let Some(node) = &controls[action as usize] else {
            return Err(UNAVAILABLE);
        };
        match available(node) {
            Ok(false) => return Err(UNAVAILABLE),
            Err(_) => continue,
            Ok(true) => {}
        }
        let child = VARIANT::from(0i32);
        let value = if action.is_adjustment() {
            match adjustment(node, action) {
                Ok(Some((current, next))) if current == next => return Ok(()),
                Ok(Some((_, next))) => Some(next),
                _ if wait < 120 => continue,
                _ => return Err(UNAVAILABLE),
            }
        } else {
            if !unsafe { node.get_accDefaultAction(&child) }.is_ok_and(|value| !value.is_empty()) {
                continue;
            }
            None
        };
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        return unsafe {
            match value {
                Some(next) => node.put_accValue(&child, &next.to_string().into()),
                None => node.accDoDefaultAction(&child),
            }
        }
        .map_err(|_| FAILED);
    }
    Err(NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_only() {
        let button = |label| actions_for(ROLE_SYSTEM_PUSHBUTTON, label);
        assert_eq!(button("Не нравится"), &[Action::Dislike]);
        assert_eq!(button("Next song"), &[Action::Next]);
        assert!(button("Нравится в плейлисте").is_empty());
        assert_eq!(button("Воспроизведение"), button("Пауза"));
        assert_eq!(button("Turn on sound"), button("Выключить звук"));
        assert!(button("Управление громкостью").is_empty());
        assert!(actions_for(ROLE_SYSTEM_SLIDER, "Пауза").is_empty());
    }

    #[test]
    fn volume_and_playback_position_stay_within_the_player_range() {
        use Action::*;
        assert_eq!(adjusted_value(VolumeUp, 0.99, 0., 1.), Some(1.));
        assert_eq!(adjusted_value(VolumeDown, 0.03, 0., 1.), Some(0.));
        assert_eq!(adjusted_value(VolumeDown, 60., 0., 100.), Some(55.));
        assert_eq!(adjusted_value(SeekBackward, 2., 0., 150.), Some(0.));
        assert_eq!(adjusted_value(SeekForward, 30., 0., 35.), Some(35.));
        assert_eq!(adjusted_value(SeekForward, 10., 0., 0.), None);
        assert_eq!(adjusted_value(VolumeUp, f64::NAN, 0., 1.), None);
    }

    #[test]
    #[ignore = "Requires a running Yandex Music desktop player"]
    fn probe() {
        let _apartment = Apartment::enter().unwrap();
        let music = Player::find().expect("Yandex Music not found");
        for _ in 0..10 {
            let windows = refresh(music.pid).expect("Player window disappeared");
            thread::sleep(Duration::from_millis(180));
            if let Some(controls) = controls(music.pid, windows, None) {
                for action in Action::ALL {
                    let Some(node) = &controls[action as usize] else {
                        println!("{} unavailable", action.label());
                        assert!(!action.initially_present(), "Missing {}", action.label());
                        continue;
                    };
                    println!(
                        "{}: {} available={}",
                        action.label(),
                        name(node),
                        available(node).unwrap()
                    );
                    if action.is_adjustment() {
                        let range = slider(node).unwrap();
                        unsafe {
                            println!(
                                "range {}..{} read-only={}",
                                range.CurrentMinimum().unwrap(),
                                range.CurrentMaximum().unwrap(),
                                range.CurrentIsReadOnly().unwrap().as_bool()
                            );
                        }
                    }
                }
                return;
            }
        }
        panic!("No accessible player");
    }
}
