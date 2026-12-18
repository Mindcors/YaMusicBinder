use crate::hotkeys::{Action, ActionMap, Shortcut};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    pub present: ActionMap<bool>,
    pub enabled: ActionMap<bool>,
    pub keys: ActionMap<Shortcut>,
}

const DEFAULT_FLAGS: u32 = MOD_CONTROL | MOD_ALT;

impl Default for Settings {
    fn default() -> Self {
        Self {
            present: Action::ALL.map(Action::initially_present),
            enabled: [true; Action::ALL.len()],
            keys: Action::ALL.map(|action| Shortcut::new(DEFAULT_FLAGS, action.default_key())),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct StoredShortcut {
    modifiers: String,
    key: String,
    enabled: Option<bool>,
    present: Option<bool>,
}

impl StoredShortcut {
    fn new(key: Shortcut, enabled: bool, present: bool) -> Self {
        Self {
            modifiers: key.modifier_names(),
            key: key.key_name(false),
            enabled: Some(enabled),
            present: Some(present),
        }
    }

    fn decode(&self) -> io::Result<Shortcut> {
        Shortcut::parse(&self.modifiers, &self.key).ok_or(io::ErrorKind::InvalidData.into())
    }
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
        let mut data: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
        let legacy_enabled: Option<bool> =
            serde_json::from_value(data.remove("Enabled").unwrap_or_default())?;
        let mut shortcuts: ActionMap<Option<StoredShortcut>> = Default::default();
        for (field, value) in data {
            if let Ok(action) = Action::deserialize(serde_json::Value::String(field)) {
                shortcuts[action as usize] = serde_json::from_value(value)?;
            }
        }
        let mut settings = Self::default();
        for action in Action::ALL {
            let i = action as usize;
            if let Some(value) = &shortcuts[i] {
                settings.present[i] = value.present.unwrap_or(true);
                settings.enabled[i] = value.enabled.or(legacy_enabled).unwrap_or(true);
                settings.keys[i] = value.decode()?;
            } else if matches!(action, Action::Like | Action::Dislike) {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        for action in [Action::Previous, Action::Next] {
            let i = action as usize;
            if shortcuts[i].is_none() {
                settings.enabled[i] = legacy_enabled.unwrap_or(true);
                settings.keys[i] = [
                    DEFAULT_FLAGS,
                    DEFAULT_FLAGS | MOD_SHIFT,
                    MOD_CONTROL | MOD_SHIFT,
                ]
                .into_iter()
                .map(|flags| Shortcut::new(flags, action.default_key()))
                .find(|&key| !settings.conflicts(action, key))
                .ok_or(io::ErrorKind::InvalidData)?;
            }
        }
        if settings
            .actions()
            .any(|a| settings.conflicts(a, settings.keys[a as usize]))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(settings)
    }

    pub fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        Action::ALL
            .into_iter()
            .filter(|&a| self.present[a as usize])
    }

    pub fn is_active(&self, action: Action) -> bool {
        self.present[action as usize] && self.enabled[action as usize]
    }

    pub fn any_enabled(&self) -> bool {
        self.actions().any(|a| self.enabled[a as usize])
    }

    pub fn active_keys(&self) -> ActionMap<Option<Shortcut>> {
        Action::ALL.map(|a| self.is_active(a).then_some(self.keys[a as usize]))
    }

    fn conflicts(&self, action: Action, key: Shortcut) -> bool {
        self.actions()
            .any(|a| a != action && self.keys[a as usize] == key)
    }

    pub fn assign(&self, action: Action, key: Shortcut) -> Result<Self, &'static str> {
        key.validate()?;
        if self.conflicts(action, key) {
            return Err("Эти клавиши уже назначены другой команде. Выберите другие.");
        }
        let mut next = *self;
        next.present[action as usize] = true;
        next.keys[action as usize] = key;
        Ok(next)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let data: BTreeMap<_, _> = Action::ALL
            .into_iter()
            .map(|action| {
                let i = action as usize;
                (
                    action,
                    StoredShortcut::new(self.keys[i], self.enabled[i], self.present[i]),
                )
            })
            .collect();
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
        assert_eq!(data.present, Action::ALL.map(Action::initially_present));
        assert_eq!(data.enabled, [true; Action::ALL.len()]);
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
    fn existing_profiles_keep_only_selected_commands_and_can_add_every_new_action() {
        let path = env::temp_dir().join(format!(
            "YaMusicBinder.playback.{}.json",
            std::process::id()
        ));
        fs::write(
            &path,
            r#"{
            "Like":{"Modifiers":"Alt, Control","Key":"P"},
            "Dislike":{"Modifiers":"None","Key":"F6","Present":false},
            "Previous":{"Modifiers":"None","Key":"F7","Enabled":false},
            "Next":{"Modifiers":"Alt","Key":"F8"},
            "Version":1
        }"#,
        )
        .unwrap();
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!(
            settings.actions().collect::<Vec<_>>(),
            [Action::Like, Action::Previous, Action::Next]
        );
        assert_eq!(settings.active_keys().iter().flatten().count(), 2);
        assert!(
            settings
                .assign(Action::PlayPause, settings.keys[Action::PlayPause as usize])
                .is_err()
        );
        settings = settings
            .assign(Action::PlayPause, Shortcut::new(MOD_ALT, VK_P))
            .unwrap();
        for (i, action) in Action::ALL.into_iter().enumerate() {
            assert_eq!(action as usize, i);
            settings = settings.assign(action, settings.keys[i]).unwrap();
            settings.enabled[i] = i % 2 == 0;
        }
        assert_eq!(settings.actions().count(), Action::ALL.len());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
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
        assert_eq!(settings.active_keys(), [None; Action::ALL.len()]);
        assert!(!settings.any_enabled());
        assert_eq!(settings.keys[0], Shortcut::new(0, VK_F6));
        settings.enabled[..4].copy_from_slice(&[false, true, true, false]);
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
            restored.active_keys()[..4],
            [None, Some(settings.keys[1]), Some(settings.keys[2]), None]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn removed_actions_keep_their_shortcuts_but_do_not_reserve_them() {
        let path =
            env::temp_dir().join(format!("YaMusicBinder.actions.{}.json", std::process::id()));
        let mut settings = Settings::default()
            .assign(Action::Like, Shortcut::new(MOD_ALT, VK_F8))
            .unwrap();
        settings.enabled[1] = false;
        settings.present.fill(false);
        settings.save(&path).unwrap();
        let empty = Settings::load(&path).unwrap();
        assert_eq!(empty, settings);
        assert_eq!(empty.actions().count(), 0);
        assert_eq!(empty.active_keys(), [None; Action::ALL.len()]);
        assert!(!empty.any_enabled());

        let next = empty.assign(Action::Next, empty.keys[0]).unwrap();
        assert_eq!(
            next.active_keys()[..4],
            [None, None, None, Some(empty.keys[0])]
        );
        next.save(&path).unwrap();
        let restored = Settings::load(&path).unwrap();
        assert_eq!(restored, next);
        assert!(restored.assign(Action::Like, restored.keys[0]).is_err());
        let added = restored.assign(Action::Dislike, restored.keys[1]).unwrap();
        assert!(added.present[1]);
        assert!(!added.is_active(Action::Dislike));
        assert!(added.assign(Action::Like, added.keys[1]).is_err());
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
