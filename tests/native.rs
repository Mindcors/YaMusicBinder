use std::ptr::null;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetDlgItem, IsWindowVisible};
use windows_sys::core::w;
use yamusicbinder::hotkeys::Action;
use yamusicbinder::settings::Startup;

#[test]
#[ignore = "Requires the Settings window to be open"]
fn native_roles() {
    unsafe {
        let root = FindWindowW(w!("YaMusicBinder.Settings"), null());
        assert!(!root.is_null());
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let client: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let count = Action::ALL.len() as i32;
        let switches = 3 + count;
        let modes = switches + count;
        let tray = modes + Startup::ALL.len() as i32;
        let update = tray + 1;
        let actions = update + 2;
        let managing = IsWindowVisible(GetDlgItem(root, actions)) != 0;
        for id in 1..actions + count {
            let control = GetDlgItem(root, id);
            assert!(!control.is_null());
            let visible = IsWindowVisible(control) != 0;
            if id >= actions {
                assert_eq!(visible, managing);
            } else if (3..=update).contains(&id) && managing {
                assert!(!visible);
            } else if id != update && !(3..modes).contains(&id) {
                assert!(visible);
            }
            if !visible {
                continue;
            }
            let item = client.ElementFromHandle(HWND(control)).unwrap();
            let kind = item.CurrentControlType().unwrap();
            let expected = if (switches..modes).contains(&id) {
                UIA_CheckBoxControlTypeId
            } else if (modes..tray).contains(&id) {
                UIA_RadioButtonControlTypeId
            } else {
                UIA_ButtonControlTypeId
            };
            let focusable = item.CurrentIsKeyboardFocusable().unwrap().as_bool();
            let name = item.CurrentName().unwrap();
            println!(
                "{id} {name} {} focusable={focusable}",
                item.CurrentLocalizedControlType().unwrap()
            );
            if id == 1 {
                println!("{}", item.CurrentProviderDescription().unwrap());
            }
            assert_eq!(kind, expected);
            assert!(focusable && !name.is_empty());
        }
        drop(client);
        CoUninitialize();
    }
}
