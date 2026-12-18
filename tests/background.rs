mod fixture;

use fixture::{Fixture, wait_until};
use std::io;
use std::ptr::null_mut;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Instant;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use yamusicbinder::hotkeys::{Action, ActionMap, Hotkeys, Shortcut};
use yamusicbinder::player;
use yamusicbinder::settings::Settings;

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

fn test_keys(flags: u32) -> ActionMap<Shortcut> {
    std::array::from_fn(|i| Shortcut::new(flags, VK_F13 + i as u16))
}

#[test]
#[ignore = "Requires Electron and free F19, F20, F23 and F24 keys"]
fn hidden_controls() {
    for layout in ["wave", "bar"] {
        let fixture = Fixture::new(layout);
        let keys = [VK_F23, VK_F24, VK_F19, VK_F20].map(|vk| Shortcut::new(0, vk));
        let mut hotkeys = Hotkeys::new(null_mut());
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
            (Action::PlayPause, "Воспроизведение"),
            (Action::PlayPause, "Пауза"),
            (Action::VolumeUp, "Управление громкостью 0.71"),
            (Action::VolumeDown, "Управление громкостью 0.66"),
            (Action::Mute, "Выключить звук"),
            (Action::Mute, "Включить звук"),
            (Action::SeekForward, "Управление таймкодом 40"),
            (Action::SeekBackward, "Управление таймкодом 30"),
            (Action::Shuffle, "В случайном порядке true"),
            (Action::Repeat, "Повтор"),
            (Action::Repeat, "Повтор списка воспроизведения"),
            (Action::Repeat, "Повтор трека"),
        ] {
            let start = Instant::now();
            let index = command as usize;
            let base = index / keys.len() * keys.len();
            let mut bindings = [None; Action::ALL.len()];
            for (slot, key) in bindings[base..].iter_mut().zip(keys) {
                *slot = Some(key);
            }
            assert_eq!(hotkeys.bind(bindings), None);
            press_twice(keys[index - base].key);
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
            let current = unsafe { GetForegroundWindow() };
            let mut active_pid = 0;
            unsafe {
                GetWindowThreadProcessId(current, &mut active_pid);
            }
            assert_eq!(
                current,
                foreground,
                "{command:?} active pid {active_pid}, player pid {}",
                fixture.child.id()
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
    let keys = test_keys(MOD_ALT | MOD_CONTROL);
    assert_eq!(hotkeys.bind(keys.map(Some)), None);
    let other = Hotkeys::new(null_mut());
    for key in keys {
        assert!(other.check(key).is_err());
    }
    assert_eq!(hotkeys.command(0, 0), None);
    assert_eq!(hotkeys.command(Action::ALL.len() + 1, 0), None);
    assert_eq!(hotkeys.command(1, 0), None);
    let data = ((VK_F13 as isize) << 16) | 3;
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
        keys: test_keys(MOD_ALT | MOD_CONTROL | MOD_SHIFT),
        present: [true; Action::ALL.len()],
        ..Settings::default()
    };
    for mask in [0xfff, 0xaaa, 0x555, 0x00f, 0xf00, 0x000, 0xfff] {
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
        keys: test_keys(MOD_ALT | MOD_SHIFT),
        present: [true; Action::ALL.len()],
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
