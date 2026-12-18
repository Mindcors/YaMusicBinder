use crate::hotkeys::Action;
use crate::settings::Settings;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

pub const OPEN: u32 = WM_APP + 1;
pub const MENU: u32 = WM_APP + 2;
pub const RECREATE: u32 = WM_APP + 3;
const NOTIFY: u32 = WM_APP + 4;
const CLASS: PCWSTR = w!("YaMusicBinder.Control");
static TASKBAR: OnceLock<u32> = OnceLock::new();

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn put(out: &mut [u16], text: &str) {
    for (dst, ch) in out.iter_mut().zip(text.encode_utf16()) {
        *dst = ch;
    }
    out[out.len() - 1] = 0;
}

pub fn alert(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            w!("YaMusicBinder"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn open_url(url: &str) -> bool {
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

pub fn instance(silent: bool) -> Result<Option<OwnedHandle>, String> {
    unsafe {
        let handle = CreateEventW(null(), 0, 0, w!("Local\\YaMusicBinder.Open"));
        if handle.is_null() {
            return Err("Не удалось запустить YaMusicBinder.".into());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let event = OwnedHandle::from_raw_handle(handle);
        if !existing {
            return Ok(Some(event));
        }
        if !silent {
            let previous = FindWindowW(CLASS, null());
            let mut pid = 0;
            if !previous.is_null() && GetWindowThreadProcessId(previous, &mut pid) != 0 {
                AllowSetForegroundWindow(pid);
            }
            SetEvent(handle);
        }
        Ok(None)
    }
}

pub fn image(size: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(null()),
            1usize as PCWSTR,
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    }
}

pub fn create_window(
    class: PCWSTR,
    proc: WNDPROC,
    title: PCWSTR,
    style: u32,
    extended: u32,
) -> Result<HWND, String> {
    unsafe {
        let instance = GetModuleHandleW(null());
        let registration = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: proc,
            lpszClassName: class,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: image(GetSystemMetrics(SM_CXICON)),
            ..Default::default()
        };
        if RegisterClassW(&registration) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err("Не удалось зарегистрировать окно YaMusicBinder.".into());
        }
        let window = CreateWindowExW(
            extended,
            class,
            title,
            style,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            Err("Не удалось открыть окно YaMusicBinder.".into())
        } else {
            Ok(window)
        }
    }
}

unsafe extern "system" fn control_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == NOTIFY {
            match l as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => {
                    PostMessageW(hwnd, OPEN, 0, 0);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    PostMessageW(hwnd, MENU, 0, 0);
                }
                _ => {}
            }
            return 0;
        }
        if TASKBAR.get() == Some(&msg) && msg != 0 {
            PostMessageW(hwnd, RECREATE, 0, 0);
            return 0;
        }
        if msg == WM_CLOSE || (msg == WM_ENDSESSION && w != 0) {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

pub struct Tray {
    pub hwnd: HWND,
    visible: bool,
}

pub enum TrayCommand {
    Open,
    Toggle(Action),
    Exit,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        TASKBAR.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        let hwnd = create_window(
            CLASS,
            Some(control_proc),
            null(),
            WS_POPUP,
            WS_EX_TOOLWINDOW,
        )?;
        Ok(Self {
            hwnd,
            visible: false,
        })
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    pub fn update(&mut self, tooltip: &str) {
        let mut data = self.data();
        data.uFlags = NIF_TIP | NIF_ICON | NIF_MESSAGE;
        data.uCallbackMessage = NOTIFY;
        data.hIcon = image(unsafe { GetSystemMetrics(SM_CXSMICON) });
        put(&mut data.szTip, tooltip);
        unsafe {
            self.visible = (self.visible && Shell_NotifyIconW(NIM_MODIFY, &data) != 0)
                || Shell_NotifyIconW(NIM_ADD, &data) != 0;
            if self.visible {
                KillTimer(self.hwnd, 1);
            } else {
                SetCoalescableTimer(self.hwnd, 1, 3000, None, 500);
            }
        }
    }

    pub fn notify(&self, message: &str) {
        if !self.visible {
            return;
        }
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_WARNING;
        put(&mut data.szInfoTitle, "YaMusicBinder");
        put(&mut data.szInfo, message);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    pub fn menu(&self, settings: &Settings) -> Option<TrayCommand> {
        let mut menu = Menu::new();
        menu.add(1, "Открыть YaMusicBinder", false);
        menu.separator();
        for action in settings.actions() {
            let i = action as usize;
            let label = format!("{}\t{}", action.label(), settings.keys[i]);
            menu.add(3 + i, &label, settings.enabled[i]);
        }
        if settings.present.contains(&true) {
            menu.separator();
        }
        menu.add(2, "Выход", false);
        match menu.show(self.hwnd, None) {
            0 => None,
            1 => Some(TrayCommand::Open),
            2 => Some(TrayCommand::Exit),
            id => Action::ALL.get(id - 3).copied().map(TrayCommand::Toggle),
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.visible {
                Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
            DestroyWindow(self.hwnd);
        }
    }
}

pub struct Menu(HMENU);

impl Menu {
    pub fn new() -> Self {
        Self(unsafe { CreatePopupMenu() })
    }

    pub fn add(&mut self, id: usize, label: &str, checked: bool) {
        let flags = if checked { MF_CHECKED } else { MF_STRING };
        unsafe {
            AppendMenuW(self.0, flags, id, wide(label).as_ptr());
        }
    }

    pub fn separator(&mut self) {
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, null());
        }
    }

    pub fn show(&self, hwnd: HWND, point: Option<POINT>) -> usize {
        unsafe {
            let p = point.unwrap_or_else(|| {
                let mut p = POINT::default();
                GetCursorPos(&mut p);
                p
            });
            SetForegroundWindow(hwnd);
            let id = TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                p.x,
                p.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            id as usize
        }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}
