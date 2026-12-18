use std::io;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use yamusicbinder::hotkeys::{Action, Hotkeys, Shortcut};
use yamusicbinder::player;
use yamusicbinder::settings::Settings;

struct Fixture {
    folder: PathBuf,
    child: Child,
}

impl Fixture {
    fn new(layout: &str) -> Self {
        let electron = env::var_os("YMB_ELECTRON").expect("Set YMB_ELECTRON to electron.exe");
        let folder = env::temp_dir().join(format!(
            "YaMusicBinder-fixture-{}-{layout}",
            std::process::id()
        ));
        fs::create_dir(&folder).unwrap();
        let child = Command::new(electron)
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/player.cjs"))
            .arg(&folder)
            .arg(layout)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let fixture = Self { folder, child };
        wait_until(|| fixture.events() == "ready\n");
        fixture
    }

    fn events(&self) -> String {
        fs::read_to_string(self.folder.join("events.log")).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::write(self.folder.join("done"), []);
        let start = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && start.elapsed() < Duration::from_secs(5)
        {
            thread::sleep(Duration::from_millis(40));
        }
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if self.folder.parent() == Some(env::temp_dir().as_path())
            && self
                .folder
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("YaMusicBinder-fixture-")
        {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(7), "Event timeout");
        thread::sleep(Duration::from_millis(15));
    }
}

fn press_twice(key: u16) {
    let inputs = [0, 0, KEYEVENTF_KEYUP].map(|flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
    let count = unsafe { SendInput(3, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    assert_eq!(count, 3, "{}", io::Error::last_os_error());
}

fn next_hotkey() -> Option<MSG> {
    let mut m = MSG::default();
    (unsafe { PeekMessageW(&mut m, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) } != 0).then_some(m)
}

#[test]
#[ignore = "Requires Electron and free F19, F20, F23 and F24 keys"]
fn hidden_controls() {
    for layout in ["wave", "bar"] {
        let fixture = Fixture::new(layout);
        let keys = [VK_F23, VK_F24, VK_F19, VK_F20].map(|vk| Shortcut::new(0, vk));
        let mut hotkeys = Hotkeys::new(null_mut());
        assert_eq!(hotkeys.bind(keys.map(Some)), None);
        let foreground = unsafe { GetForegroundWindow() };
        let mut expected = "ready\n".to_string();
        let running = AtomicBool::new(false);
        for (command, label) in [
            (Action::Like, "Нравится true"),
            (Action::Dislike, "Не нравится true"),
            (Action::Like, "Нравится false"),
            (Action::Dislike, "Не нравится false"),
            (Action::Previous, "Предыдущая песня"),
            (Action::Next, "Следующая песня"),
        ] {
            let start = Instant::now();
            press_twice(keys[command as usize].key);
            let mut message = None;
            wait_until(|| {
                message = next_hotkey();
                message.is_some()
            });
            let m = message.unwrap();
            let selected = hotkeys.command(m.wParam, m.lParam).unwrap();
            assert_eq!(selected, command);
            let pid = fixture.child.id();
            thread::scope(|s| {
                s.spawn(|| player::send(pid, selected, &running))
                    .join()
                    .unwrap()
                    .unwrap()
            });
            expected.push_str(&format!("player {label}\n"));
            wait_until(|| fixture.events().len() >= expected.len());
            assert_eq!(fixture.events(), expected);
            assert!(next_hotkey().is_none(), "Held key repeated");
            assert_eq!(
                unsafe { GetForegroundWindow() },
                foreground,
                "Foreground changed during test"
            );
            println!("{layout} {label} {:?}", start.elapsed());
        }
        let cancelled = AtomicBool::new(true);
        assert!(player::send(fixture.child.id(), Action::Previous, &cancelled).is_ok());
        assert_eq!(
            player::send(fixture.child.id(), Action::Next, &running),
            Err(player::UNAVAILABLE)
        );
        assert_eq!(fixture.events(), expected);
        hotkeys.release();
        for key in keys {
            hotkeys.check(key).unwrap();
        }
    }
}

#[test]
fn conflicts_and_release() {
    let mut hotkeys = Hotkeys::new(null_mut());
    let keys =
        [VK_F17, VK_F18, VK_F21, VK_F22].map(|key| Shortcut::new(MOD_ALT | MOD_CONTROL, key));
    assert_eq!(hotkeys.bind(keys.map(Some)), None);
    let other = Hotkeys::new(null_mut());
    for key in keys {
        assert!(other.check(key).is_err());
    }
    assert_eq!(hotkeys.command(0, 0), None);
    assert_eq!(hotkeys.command(5, 0), None);
    assert_eq!(hotkeys.command(1, 0), None);
    let data = ((VK_F17 as isize) << 16) | 3;
    assert_eq!(hotkeys.command(1, data), Some(Action::Like));
    drop(hotkeys);
    for key in keys {
        other.check(key).unwrap();
    }
}

#[test]
fn disabled_shortcuts_are_free_and_other_commands_keep_their_ids() {
    let mut hotkeys = Hotkeys::new(null_mut());
    let other = Hotkeys::new(null_mut());
    let mut settings = Settings {
        keys: [VK_F13, VK_F14, VK_F15, VK_F16]
            .map(|key| Shortcut::new(MOD_ALT | MOD_CONTROL | MOD_SHIFT, key)),
        ..Settings::default()
    };
    for mask in (0..16).rev().chain([15]) {
        settings.enabled = std::array::from_fn(|i| mask & (1 << i) != 0);
        assert_eq!(hotkeys.bind(settings.active_keys()), None);
        for (i, key) in settings.keys.iter().enumerate() {
            assert_eq!(other.check(*key).is_err(), settings.enabled[i]);
            let data = ((key.key as isize) << 16) | key.modifiers as isize;
            assert_eq!(
                hotkeys.command(i + 1, data),
                settings.enabled[i].then_some(Action::ALL[i])
            );
        }
    }
}

#[test]
fn removing_an_action_releases_only_its_shortcut() {
    let mut hotkeys = Hotkeys::new(null_mut());
    let other = Hotkeys::new(null_mut());
    let mut settings = Settings {
        keys: [VK_F13, VK_F14, VK_F15, VK_F16].map(|key| Shortcut::new(MOD_ALT | MOD_SHIFT, key)),
        ..Settings::default()
    };
    assert_eq!(hotkeys.bind(settings.active_keys()), None);
    let key = settings.keys[1];
    let message = ((key.key as isize) << 16) | key.modifiers as isize;
    settings.present[1] = false;
    assert_eq!(hotkeys.bind(settings.active_keys()), None);
    assert_eq!(hotkeys.command(2, message), None);
    other.check(key).unwrap();
    for action in settings.actions() {
        assert!(other.check(settings.keys[action as usize]).is_err());
    }
    let restored = settings.assign(Action::Dislike, key).unwrap();
    assert_eq!(hotkeys.bind(restored.active_keys()), None);
    assert_eq!(hotkeys.command(2, message), Some(Action::Dislike));
}

#[test]
fn occupied_shortcut_can_be_retried_without_interrupting_another_action() {
    let mut hotkeys = Hotkeys::new(null_mut());
    let mut other = Hotkeys::new(null_mut());
    let like = Shortcut::new(MOD_CONTROL | MOD_SHIFT, VK_F19);
    let next = Shortcut::new(MOD_CONTROL | MOD_SHIFT, VK_F20);
    let message = |key: Shortcut| ((key.key as isize) << 16) | key.modifiers as isize;
    hotkeys.enable(Action::Next, next).unwrap();
    other.enable(Action::Dislike, like).unwrap();
    assert!(hotkeys.enable(Action::Like, like).is_err());
    assert_eq!(hotkeys.command(1, message(like)), None);
    assert_eq!(hotkeys.command(4, message(next)), Some(Action::Next));
    assert!(other.check(next).is_err());
    other.release();
    hotkeys.enable(Action::Like, like).unwrap();
    assert_eq!(hotkeys.command(1, message(like)), Some(Action::Like));
    assert_eq!(hotkeys.command(4, message(next)), Some(Action::Next));
}
