use serde::{Deserialize, Serialize};
use std::fmt;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Action {
    Like,
    Dislike,
    Previous,
    Next,
    PlayPause,
    VolumeUp,
    VolumeDown,
    Mute,
    SeekBackward,
    SeekForward,
    Shuffle,
    Repeat,
}

pub type ActionMap<T> = [T; Action::ALL.len()];

impl Action {
    pub const ALL: [Self; 12] = [
        Self::Like,
        Self::Dislike,
        Self::Previous,
        Self::Next,
        Self::PlayPause,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Mute,
        Self::SeekBackward,
        Self::SeekForward,
        Self::Shuffle,
        Self::Repeat,
    ];

    pub fn initially_present(self) -> bool {
        matches!(
            self,
            Self::Like | Self::Dislike | Self::Previous | Self::Next
        )
    }

    pub fn is_adjustment(self) -> bool {
        matches!(
            self,
            Self::VolumeUp | Self::VolumeDown | Self::SeekBackward | Self::SeekForward
        )
    }

    pub fn default_key(self) -> u16 {
        match self {
            Self::Like => VK_F,
            Self::Dislike => VK_D,
            Self::Previous => VK_LEFT,
            Self::Next => VK_RIGHT,
            Self::PlayPause => VK_P,
            Self::VolumeUp => VK_UP,
            Self::VolumeDown => VK_DOWN,
            Self::Mute => VK_M,
            Self::SeekBackward => VK_J,
            Self::SeekForward => VK_L,
            Self::Shuffle => VK_S,
            Self::Repeat => VK_R,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Like => "Нравится",
            Self::Dislike => "Не нравится",
            Self::Previous => "Предыдущий трек",
            Self::Next => "Следующий трек",
            Self::PlayPause => "Пуск / пауза",
            Self::VolumeUp => "Громче",
            Self::VolumeDown => "Тише",
            Self::Mute => "Без звука",
            Self::SeekBackward => "На 10 с назад",
            Self::SeekForward => "На 10 с вперёд",
            Self::Shuffle => "Перемешать",
            Self::Repeat => "Режим повтора",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shortcut {
    pub modifiers: u32,
    pub key: u16,
}

const MODIFIERS: [(u32, &str, &str); 4] = [
    (MOD_ALT, "Alt", "Alt"),
    (MOD_CONTROL, "Control", "Ctrl"),
    (MOD_SHIFT, "Shift", "Shift"),
    (MOD_WIN, "Windows", "Win"),
];

const NAMED: &[(u16, &str, &str)] = &[
    (VK_BACK, "Back", "Backspace"),
    (VK_TAB, "Tab", "Tab"),
    (VK_CLEAR, "Clear", "Clear"),
    (VK_RETURN, "Return", "Enter"),
    (VK_PAUSE, "Pause", "Pause"),
    (VK_CAPITAL, "Capital", "Caps Lock"),
    (VK_ESCAPE, "Escape", "Esc"),
    (VK_SPACE, "Space", "Пробел"),
    (VK_PRIOR, "PageUp", "PgUp"),
    (VK_NEXT, "PageDown", "PgDn"),
    (VK_END, "End", "End"),
    (VK_HOME, "Home", "Home"),
    (VK_LEFT, "Left", "←"),
    (VK_UP, "Up", "↑"),
    (VK_RIGHT, "Right", "→"),
    (VK_DOWN, "Down", "↓"),
    (VK_SELECT, "Select", "Select"),
    (VK_PRINT, "Print", "Print"),
    (VK_EXECUTE, "Execute", "Execute"),
    (VK_SNAPSHOT, "Snapshot", "PrtSc"),
    (VK_INSERT, "Insert", "Insert"),
    (VK_DELETE, "Delete", "Delete"),
    (VK_HELP, "Help", "Help"),
    (VK_APPS, "Apps", "Меню"),
    (VK_SLEEP, "Sleep", "Сон"),
    (VK_MULTIPLY, "Multiply", "Num ×"),
    (VK_ADD, "Add", "Num +"),
    (VK_SEPARATOR, "Separator", "Num ,"),
    (VK_SUBTRACT, "Subtract", "Num −"),
    (VK_DECIMAL, "Decimal", "Num ."),
    (VK_DIVIDE, "Divide", "Num /"),
    (VK_NUMLOCK, "NumLock", "Num Lock"),
    (VK_SCROLL, "Scroll", "Scroll Lock"),
    (VK_BROWSER_BACK, "BrowserBack", "Назад"),
    (VK_BROWSER_FORWARD, "BrowserForward", "Вперёд"),
    (VK_BROWSER_REFRESH, "BrowserRefresh", "Обновить"),
    (VK_BROWSER_STOP, "BrowserStop", "Остановить"),
    (VK_BROWSER_SEARCH, "BrowserSearch", "Поиск"),
    (VK_BROWSER_FAVORITES, "BrowserFavorites", "Закладки"),
    (VK_BROWSER_HOME, "BrowserHome", "Главная"),
    (VK_VOLUME_MUTE, "VolumeMute", "Без звука"),
    (VK_VOLUME_DOWN, "VolumeDown", "Звук −"),
    (VK_VOLUME_UP, "VolumeUp", "Звук +"),
    (VK_MEDIA_NEXT_TRACK, "MediaNextTrack", "След. трек"),
    (VK_MEDIA_PREV_TRACK, "MediaPreviousTrack", "Пред. трек"),
    (VK_MEDIA_STOP, "MediaStop", "Стоп"),
    (VK_MEDIA_PLAY_PAUSE, "MediaPlayPause", "Пуск/пауза"),
    (VK_LAUNCH_MAIL, "LaunchMail", "Почта"),
    (VK_LAUNCH_MEDIA_SELECT, "SelectMedia", "Медиа"),
    (VK_LAUNCH_APP1, "LaunchApplication1", "Приложение 1"),
    (VK_LAUNCH_APP2, "LaunchApplication2", "Приложение 2"),
    (VK_OEM_1, "Oem1", ";"),
    (VK_OEM_PLUS, "OemPlus", "+"),
    (VK_OEM_COMMA, "OemComma", ","),
    (VK_OEM_MINUS, "OemMinus", "−"),
    (VK_OEM_PERIOD, "OemPeriod", "."),
    (VK_OEM_2, "OemQuestion", "/"),
    (VK_OEM_3, "Oem3", "`"),
    (VK_OEM_4, "OemOpenBrackets", "["),
    (VK_OEM_5, "Oem5", "\\"),
    (VK_OEM_6, "Oem6", "]"),
    (VK_OEM_7, "OemQuotes", "'"),
    (VK_OEM_8, "Oem8", "OEM 8"),
    (VK_OEM_102, "OemBackslash", "\\"),
];

pub const SPECIAL: [u16; 12] = [
    VK_ESCAPE,
    VK_TAB,
    VK_SNAPSHOT,
    VK_PAUSE,
    VK_APPS,
    VK_VOLUME_UP,
    VK_VOLUME_DOWN,
    VK_VOLUME_MUTE,
    VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_STOP,
    VK_MEDIA_PREV_TRACK,
    VK_MEDIA_NEXT_TRACK,
];

pub fn is_modifier(key: u16) -> bool {
    matches!(
        key,
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT..=VK_RMENU
    )
}

pub fn held_modifiers() -> u32 {
    let down = |key| unsafe { GetKeyState(key as i32) < 0 };
    (u32::from(down(VK_MENU)) * MOD_ALT)
        | (u32::from(down(VK_CONTROL)) * MOD_CONTROL)
        | (u32::from(down(VK_SHIFT)) * MOD_SHIFT)
        | (u32::from(down(VK_LWIN) || down(VK_RWIN)) * MOD_WIN)
}

impl Shortcut {
    pub const fn new(modifiers: u32, key: u16) -> Self {
        Self { modifiers, key }
    }

    pub fn validate(self) -> Result<(), &'static str> {
        if self.key == VK_F12 {
            Err("Windows резервирует F12 для отладчика. Выберите другую клавишу.")
        } else if self.modifiers & !15 != 0
            || !matches!(self.key, VK_CANCEL..=0xfe)
            || is_modifier(self.key)
            || matches!(self.key, 4..=7 | VK_PROCESSKEY | VK_PACKET)
            || (self.key == VK_F4 && self.modifiers == MOD_ALT)
        {
            Err("Windows не поддерживает эту клавишу. Выберите другую.")
        } else {
            Ok(())
        }
    }

    pub fn key_name(self, display: bool) -> String {
        match self.key {
            VK_A..=VK_Z => (self.key as u8 as char).to_string(),
            VK_0..=VK_9 if display => (self.key - VK_0).to_string(),
            VK_0..=VK_9 => format!("D{}", self.key - VK_0),
            VK_NUMPAD0..=VK_NUMPAD9 if display => format!("Num {}", self.key - VK_NUMPAD0),
            VK_NUMPAD0..=VK_NUMPAD9 => format!("NumPad{}", self.key - VK_NUMPAD0),
            VK_F1..=VK_F24 => format!("F{}", self.key - VK_F1 + 1),
            key => NAMED
                .iter()
                .find(|e| e.0 == key)
                .map(|&(_, name, label)| if display { label } else { name }.to_owned())
                .unwrap_or_else(|| format!("VK{key:02X}")),
        }
    }

    pub fn caps(self) -> Vec<String> {
        let mut keys = Vec::with_capacity(5);
        for index in [3, 1, 0, 2] {
            let (flag, _, display) = MODIFIERS[index];
            if self.modifiers & flag != 0 {
                keys.push(display.to_owned());
            }
        }
        keys.push(self.key_name(true));
        keys
    }

    pub fn modifier_names(self) -> String {
        if self.modifiers == 0 {
            return "None".to_owned();
        }
        MODIFIERS
            .iter()
            .filter(|e| self.modifiers & e.0 != 0)
            .map(|e| e.1)
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn parse(modifiers: &str, key: &str) -> Option<Self> {
        let mut flags = 0;
        if modifiers != "None" {
            for part in modifiers.split(',') {
                flags |= MODIFIERS.iter().find(|e| e.1 == part.trim())?.0;
            }
        }
        let number = |prefix| key.strip_prefix(prefix).and_then(|n| n.parse::<u16>().ok());
        let vk = match key {
            "Enter" => VK_RETURN,
            "CapsLock" => VK_CAPITAL,
            "PrintScreen" => VK_SNAPSHOT,
            "Prior" => VK_PRIOR,
            "Next" => VK_NEXT,
            "OemSemicolon" => VK_OEM_1,
            "Oem2" => VK_OEM_2,
            "OemTilde" => VK_OEM_3,
            "Oem4" => VK_OEM_4,
            "OemPipe" => VK_OEM_5,
            "OemCloseBrackets" => VK_OEM_6,
            "Oem7" => VK_OEM_7,
            "Oem102" => VK_OEM_102,
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() => {
                key.as_bytes()[0] as u16
            }
            _ if key.starts_with("NumPad") => VK_NUMPAD0 + number("NumPad").filter(|n| *n <= 9)?,
            _ if key.starts_with("VK") => u16::from_str_radix(&key[2..], 16).ok()?,
            _ if key.len() == 2 && key.starts_with('D') => VK_0 + number("D")?,
            _ if key.starts_with('F') => {
                VK_F1 - 1 + number("F").filter(|n| (1..=24).contains(n))?
            }
            _ => NAMED.iter().find(|e| e.1 == key)?.0,
        };
        let shortcut = Self::new(flags, vk);
        shortcut.validate().ok().map(|()| shortcut)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.caps().join(" + "))
    }
}

pub struct Hotkeys {
    hwnd: HWND,
    keys: ActionMap<Option<Shortcut>>,
}

impl Hotkeys {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            keys: [None; Action::ALL.len()],
        }
    }

    fn register(&self, id: i32, key: Shortcut) -> Result<(), String> {
        key.validate()?;
        if unsafe { RegisterHotKey(self.hwnd, id, key.modifiers | MOD_NOREPEAT, key.key.into()) }
            == 0
        {
            Err(format!(
                "Не удалось занять {key}. Выберите другое сочетание."
            ))
        } else {
            Ok(())
        }
    }

    pub fn check(&self, key: Shortcut) -> Result<(), String> {
        const TEST: i32 = 0xBFFF;
        self.register(TEST, key)?;
        unsafe {
            UnregisterHotKey(self.hwnd, TEST);
        }
        Ok(())
    }

    pub fn enable(&mut self, action: Action, key: Shortcut) -> Result<(), String> {
        let mut keys = self.keys;
        keys[action as usize] = Some(key);
        self.bind(keys).map_or(Ok(()), Err)
    }

    pub fn bind(&mut self, keys: ActionMap<Option<Shortcut>>) -> Option<String> {
        for (i, current) in self.keys.iter_mut().enumerate() {
            if *current != keys[i] && current.take().is_some() {
                unsafe {
                    UnregisterHotKey(self.hwnd, i as i32 + 1);
                }
            }
        }
        let mut first = None;
        for (i, key) in keys.into_iter().enumerate() {
            let Some(key) = key.filter(|_| self.keys[i].is_none()) else {
                continue;
            };
            match self.register(i as i32 + 1, key) {
                Ok(()) => self.keys[i] = Some(key),
                Err(message) => {
                    first.get_or_insert(message);
                }
            }
        }
        first
    }

    pub fn release(&mut self) {
        self.bind([None; Action::ALL.len()]);
    }

    pub fn command(&self, id: usize, data: isize) -> Option<Action> {
        let index = id.checked_sub(1)?;
        let key = self.keys.get(index).copied().flatten()?;
        (key.key as isize == data >> 16 && key.modifiers == data as u32 & 0xFFFF)
            .then(|| Action::ALL[index])
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_key_names() {
        for vk in 1..=254 {
            let k = Shortcut::new(MOD_ALT | MOD_CONTROL | MOD_WIN | MOD_SHIFT, vk);
            if k.validate().is_ok() {
                assert_eq!(
                    Shortcut::parse(&k.modifier_names(), &k.key_name(false)),
                    Some(k)
                );
            }
        }
        assert_eq!(
            Shortcut::parse("None", "NumPad0").unwrap().to_string(),
            "Num 0"
        );
        assert_eq!(
            Shortcut::parse("Alt, Control", "Left").unwrap().to_string(),
            "Ctrl + Alt + ←"
        );
        assert_eq!(
            Shortcut::parse("None", "OemSemicolon"),
            Some(Shortcut::new(0, VK_OEM_1))
        );
        for key in SPECIAL {
            assert!(Shortcut::new(0, key).validate().is_ok());
        }
    }

    #[test]
    fn invalid_input() {
        for (flags, name) in [
            ("None", "F12"),
            ("Alt", "F4"),
            ("None", "F25"),
            ("None", "VK10"),
            ("None", "NumPad10"),
            ("Control", "None"),
            ("Bad", "F1"),
            ("None", "VKFFFF"),
        ] {
            assert!(Shortcut::parse(flags, name).is_none());
        }
    }
}
