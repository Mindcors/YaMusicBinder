use crate::hotkeys::{Action, Shortcut};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::{env, fs};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::core::w;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub enabled: [bool; 4],
    pub keys: [Shortcut; 4],
}

const DEFAULT_FLAGS: u32 = MOD_CONTROL | MOD_ALT;

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: [true; 4],
            keys: [VK_F, VK_D, VK_LEFT, VK_RIGHT].map(|key| Shortcut::new(DEFAULT_FLAGS, key)),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct StoredShortcut {
    modifiers: String,
    key: String,
    enabled: Option<bool>,
}

impl StoredShortcut {
    fn new(key: Shortcut, enabled: bool) -> Self {
        Self {
            modifiers: key.modifier_names(),
            key: key.key_name(false),
            enabled: Some(enabled),
        }
    }

    fn decode(self) -> io::Result<Shortcut> {
        Shortcut::parse(&self.modifiers, &self.key).ok_or(io::ErrorKind::InvalidData.into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Profile {
    like: StoredShortcut,
    dislike: StoredShortcut,
    #[serde(rename = "Enabled", skip_serializing)]
    legacy_enabled: Option<bool>,
    previous: Option<StoredShortcut>,
    next: Option<StoredShortcut>,
}

impl Settings {
    pub fn path() -> io::Result<PathBuf> {
        let home = env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
        Ok(PathBuf::from(home)
            .join("YaMusicBinder")
            .join("settings.json"))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let data: Profile =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
        let mut enabled = [data.legacy_enabled.unwrap_or(true); 4];
        let mut keys = Self::default().keys;
        let stored = [
            Some(data.like),
            Some(data.dislike),
            data.previous,
            data.next,
        ];
        for (i, stored) in stored.into_iter().enumerate() {
            if let Some(value) = stored {
                enabled[i] = value.enabled.unwrap_or(enabled[i]);
                keys[i] = value.decode()?;
            } else {
                let key = keys[i].key;
                keys[i] = [
                    DEFAULT_FLAGS,
                    DEFAULT_FLAGS | MOD_SHIFT,
                    MOD_CONTROL | MOD_SHIFT,
                ]
                .into_iter()
                .map(|flags| Shortcut::new(flags, key))
                .find(|key| !keys[..i].contains(key))
                .ok_or(io::ErrorKind::InvalidData)?;
            }
        }
        if keys.iter().enumerate().any(|(i, k)| keys[..i].contains(k)) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self { enabled, keys })
    }

    pub fn any_enabled(&self) -> bool {
        self.enabled.contains(&true)
    }

    pub fn active_keys(&self) -> [Option<Shortcut>; 4] {
        std::array::from_fn(|i| self.enabled[i].then_some(self.keys[i]))
    }

    pub fn assign(&self, action: Action, key: Shortcut) -> Result<Self, &'static str> {
        key.validate()?;
        if self
            .keys
            .iter()
            .enumerate()
            .any(|(i, &k)| i != action as usize && k == key)
        {
            return Err("Эти клавиши уже назначены другой команде. Выберите другие.");
        }
        let mut next = *self;
        next.keys[action as usize] = key;
        Ok(next)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let [like, dislike, previous, next] =
            std::array::from_fn(|i| StoredShortcut::new(self.keys[i], self.enabled[i]));
        let data = Profile {
            like,
            dislike,
            legacy_enabled: None,
            previous: Some(previous),
            next: Some(next),
        };
        let bytes = serde_json::to_vec_pretty(&data)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)
    }
}

const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("YaMusicBinder");

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Startup {
    #[default]
    Manual,
    Windows,
    WithMusic,
}

impl Startup {
    pub const ALL: [Self; 3] = [Self::Manual, Self::Windows, Self::WithMusic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Вручную",
            Self::Windows => "С Windows",
            Self::WithMusic => "С Яндекс Музыкой",
        }
    }

    fn command(self, exe: &Path) -> String {
        let flag = match self {
            Self::Manual => return String::new(),
            Self::Windows => "--tray",
            Self::WithMusic => "--watch",
        };
        format!("\"{}\" {flag}", exe.display())
    }

    fn decode(command: &str) -> Self {
        if command.is_empty() {
            Self::Manual
        } else if command.ends_with(" --watch") {
            Self::WithMusic
        } else {
            Self::Windows
        }
    }

    pub fn read() -> Result<(Self, bool), &'static str> {
        let error = "Windows не разрешила прочитать параметры автозапуска.";
        let mut buffer = [0u16; 512];
        let mut size = size_of_val(&buffer) as u32;
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match result {
            ERROR_FILE_NOT_FOUND => Ok((Self::Manual, true)),
            ERROR_SUCCESS => {
                let text =
                    String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]);
                let mode = Self::decode(&text);
                let current = mode.command(&env::current_exe().map_err(|_| error)?);
                Ok((mode, current.eq_ignore_ascii_case(&text)))
            }
            _ => Err(error),
        }
    }

    pub fn save(self) -> Result<(), &'static str> {
        let error = "Windows не разрешила изменить автозапуск. Проверьте права доступа.";
        let code = if self == Self::Manual {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
        } else {
            let text = self.command(&env::current_exe().map_err(|_| error)?);
            let value: Vec<_> = text.encode_utf16().chain([0]).collect();
            if value.len() > 260 {
                return Err(
                    "Путь слишком длинный. Перенесите программу в папку с коротким именем.",
                );
            }
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    NAME,
                    REG_SZ,
                    value.as_ptr().cast(),
                    (value.len() * 2) as u32,
                )
            }
        };
        if code == ERROR_SUCCESS || (self == Self::Manual && code == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_profile_and_shortcut_assignment() {
        let path = env::temp_dir().join(format!("YaMusicBinder.{}.json", std::process::id()));
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        fs::write(&path, r#"{"Like":{"Modifiers":"Alt, Control","Key":"Left"},"Dislike":{"Modifiers":"None","Key":"NumPad0"},"Enabled":true}"#).unwrap();
        let data = Settings::load(&path).unwrap();
        assert_eq!(data.enabled, [true; 4]);
        assert_eq!(data.keys[0].key, VK_LEFT);
        assert_eq!(data.keys[2].modifiers, DEFAULT_FLAGS | MOD_SHIFT);
        assert_eq!(data.keys[1], Shortcut::new(0, VK_NUMPAD0));
        assert!(data.assign(Action::Next, data.keys[1]).is_err());
        let next = data
            .assign(Action::Next, Shortcut::new(0, VK_RIGHT))
            .unwrap();
        next.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), next);
        fs::write(&path, b"{}").unwrap();
        assert!(Settings::load(&path).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn disabled_legacy_profile_and_individual_switches_round_trip() {
        let path = env::temp_dir().join(format!(
            "YaMusicBinder.switches.{}.json",
            std::process::id()
        ));
        fs::write(&path, r#"{"Like":{"Modifiers":"None","Key":"F6"},"Dislike":{"Modifiers":"Alt","Key":"F7"},"Enabled":false}"#).unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!(settings.active_keys(), [None; 4]);
        assert!(!settings.any_enabled());
        assert_eq!(settings.keys[0], Shortcut::new(0, VK_F6));
        settings.enabled = [false, true, true, false];
        settings = settings
            .assign(Action::Next, Shortcut::new(0, VK_F8))
            .unwrap();
        settings.save(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(saved.get("Enabled").is_none());
        assert_eq!(saved["Like"]["Enabled"], false);
        assert_eq!(saved["Previous"]["Enabled"], true);
        let restored = Settings::load(&path).unwrap();
        assert_eq!(restored, settings);
        assert!(restored.any_enabled());
        assert_eq!(
            restored.active_keys(),
            [None, Some(settings.keys[1]), Some(settings.keys[2]), None]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn startup_modes() {
        for mode in Startup::ALL {
            let text = mode.command(Path::new(r"D:\Моя музыка\YaMusicBinder.exe"));
            assert_eq!(Startup::decode(&text), mode);
            if mode != Startup::Manual {
                assert!(text.starts_with('"') && text.contains("\" --"));
            }
        }
    }
}
