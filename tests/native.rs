use std::ptr::null;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetDlgItem};
use windows_sys::core::w;

#[test]
#[ignore = "Requires the Settings window to be open"]
fn native_roles() {
    unsafe {
        let root = FindWindowW(w!("YaMusicBinder.Settings"), null());
        assert!(!root.is_null());
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let client: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let mut matched = 0;
        for id in 1..=14 {
            let item = client
                .ElementFromHandle(HWND(GetDlgItem(root, id)))
                .unwrap();
            let kind = item.CurrentControlType().unwrap();
            let expected = match id {
                7..=10 => UIA_CheckBoxControlTypeId,
                11..=13 => UIA_RadioButtonControlTypeId,
                _ => UIA_ButtonControlTypeId,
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
            if kind == expected && focusable && !name.is_empty() {
                matched += 1;
            }
        }
        drop(client);
        CoUninitialize();
        assert_eq!(matched, 14);
    }
}
