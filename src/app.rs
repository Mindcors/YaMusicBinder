use crate::hotkeys::{Action, Hotkeys, Shortcut, held_modifiers, is_modifier};
use crate::platform::{self, Tray, TrayCommand};
use crate::player::{self, Player};
use crate::settings::{Settings, Startup};
use crate::ui::{Event, View, Window};
use crate::update;
use std::collections::VecDeque;
use std::env;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const POLL: Duration = Duration::from_secs(2);
const MAX_ADJUSTMENT_AGE: Duration = Duration::from_secs(1);

struct Job {
    pid: u32,
    action: Action,
    handle: JoinHandle<Result<(), &'static str>>,
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    pending: VecDeque<(Action, Instant)>,
}

impl Job {
    fn start(
        pid: u32,
        action: Action,
        pending: VecDeque<(Action, Instant)>,
    ) -> std::io::Result<Self> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let handle = thread::Builder::new().spawn(move || player::send(pid, action, &flag))?;
        Ok(Self {
            pid,
            action,
            handle,
            cancelled,
            deadline: Instant::now() + Duration::from_secs(5),
            pending,
        })
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn enqueue(&mut self, action: Action) {
        if self.action.is_adjustment()
            && action.is_adjustment()
            && !self.cancelled.load(Ordering::Acquire)
            && self.pending.len() < 12
        {
            self.pending.push_back((action, Instant::now()));
        }
    }
}

struct App {
    hotkeys: Hotkeys,
    tray: Tray,
    show_tray: bool,
    view: View,
    window: Option<Window>,
    position: Option<POINT>,
    path: PathBuf,
    player: Option<Player>,
    scan: Instant,
    job: Option<Job>,
    pressed: Option<Shortcut>,
}

pub fn run() -> Result<(), String> {
    let watch = env::args_os().any(|arg| arg == "--watch");
    let silent = watch || env::args_os().any(|arg| arg == "--tray");
    let Some(event) = platform::instance(silent)? else {
        return Ok(());
    };
    let path = Settings::path().map_err(|_| "Windows не сообщила путь к локальным настройкам.")?;
    let mut app = App::new(path, !watch)?;
    let error = match Settings::load(&app.path) {
        Ok(settings) => {
            app.view.settings = settings;
            None
        }
        Err(_) => {
            app.view.settings.enabled.fill(false);
            Some(
                "Не удалось прочитать настройки. Проверьте сочетания и включите горячие клавиши."
                    .to_owned(),
            )
        }
    };
    app.player = Player::find();
    app.scan = Instant::now() + POLL;
    app.apply(error);
    if !silent {
        app.show()?;
    } else if !app.view.key_error.is_empty() {
        app.tray.notify(&app.view.key_error);
    }
    app.pump(event)
}

impl App {
    fn new(path: PathBuf, show_tray: bool) -> Result<Self, String> {
        let tray = Tray::new()?;
        Ok(Self {
            hotkeys: Hotkeys::new(tray.hwnd),
            tray,
            show_tray,
            view: View::default(),
            window: None,
            position: None,
            path,
            player: None,
            scan: Instant::now(),
            job: None,
            pressed: None,
        })
    }

    fn pump(&mut self, event: OwnedHandle) -> Result<(), String> {
        let mut updates = update::Check::new();
        loop {
            if updates.poll() {
                self.view.update_available = true;
                self.update();
            }
            let mut handles = [event.as_raw_handle(), null_mut(), null_mut(), null_mut()];
            let mut count = 1;
            let mut deadline = None;
            if let Some(player) = &self.player {
                handles[count] = player.process.as_raw_handle();
                count += 1;
            } else {
                deadline = Some(self.scan);
            }
            if let Some(job) = &self.job {
                handles[count] = job.handle.as_raw_handle();
                count += 1;
                if !job.cancelled.load(Ordering::Acquire) {
                    deadline = Some(deadline.map_or(job.deadline, |d| d.min(job.deadline)));
                }
            }
            if let Some(worker) = &updates.worker {
                handles[count] = worker.as_raw_handle();
                count += 1;
            } else if let Some(retry) = updates.retry_at() {
                deadline = Some(deadline.map_or(retry, |d| d.min(retry)));
            }
            let timeout = deadline.map_or(INFINITE, |d| {
                d.saturating_duration_since(Instant::now()).as_millis() as u32 + 1
            });
            let result = unsafe {
                MsgWaitForMultipleObjectsEx(
                    count as u32,
                    handles.as_ptr(),
                    timeout,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            if result == WAIT_FAILED {
                return Err("Windows не смогла дождаться события.".into());
            }
            if result == WAIT_OBJECT_0 {
                self.show()?;
            }
            self.monitor();
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                if msg.hwnd == self.tray.hwnd {
                    match msg.message {
                        WM_HOTKEY => {
                            if let Some(action) = self.hotkeys.command(msg.wParam, msg.lParam) {
                                self.send(action);
                            }
                            continue;
                        }
                        platform::OPEN => {
                            self.show()?;
                            continue;
                        }
                        platform::MENU => {
                            match self.tray.menu(&self.view.settings) {
                                Some(TrayCommand::Open) => self.show()?,
                                Some(TrayCommand::Toggle(action)) => {
                                    self.handle(Event::Toggle(action));
                                    if !self.view.key_error.is_empty() {
                                        self.tray.notify(&self.view.key_error);
                                    }
                                }
                                Some(TrayCommand::Exit) => return Ok(()),
                                None => {}
                            }
                            continue;
                        }
                        platform::RECREATE | WM_TIMER => {
                            self.update();
                            continue;
                        }
                        _ => {}
                    }
                }
                if self
                    .window
                    .as_ref()
                    .is_some_and(|window| window.has_target(&msg))
                {
                    if self.view.recording.is_some() && self.capture_key(&msg) {
                        continue;
                    }
                    if let Some(event) = self
                        .window
                        .as_ref()
                        .and_then(|window| window.event(&msg, &self.view))
                    {
                        self.handle(event);
                        continue;
                    }
                }
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }

    fn monitor(&mut self) {
        let lost = self.player.as_ref().is_some_and(|p| unsafe {
            WaitForSingleObject(p.process.as_raw_handle(), 0) == WAIT_OBJECT_0
        });
        if lost || (self.player.is_none() && Instant::now() >= self.scan) {
            self.player = Player::find();
            self.scan = Instant::now() + POLL;
            if lost || self.player.is_some() {
                let error = (!self.view.settings.any_enabled() || self.view.recording.is_some())
                    .then(|| self.view.key_error.clone());
                self.apply(error);
                if !self.view.key_error.is_empty() && self.window.is_none() {
                    self.tray.notify(&self.view.key_error);
                }
            }
        }
        let Some(job) = &self.job else {
            return;
        };
        if job.handle.is_finished() {
            let mut job = self.job.take().unwrap();
            let reply = job
                .handle
                .join()
                .unwrap_or(Err("Не удалось выполнить команду."));
            if job.cancelled.load(Ordering::Acquire) {
                return;
            }
            self.result(reply);
            job.pending.retain(|&(action, pressed)| {
                pressed.elapsed() < MAX_ADJUSTMENT_AGE && self.view.settings.is_active(action)
            });
            if reply.is_ok()
                && let Some((action, _)) = job.pending.pop_front()
            {
                self.start(action, job.pending);
            }
        } else if Instant::now() >= job.deadline && !job.cancelled.load(Ordering::Acquire) {
            job.cancel();
            self.result(Err(player::TIMEOUT));
        }
    }

    fn send(&mut self, action: Action) {
        if self.job.is_some() {
            self.monitor();
        }
        if !self.view.settings.is_active(action) || self.view.recording.is_some() {
            return;
        }
        if let Some(job) = &mut self.job {
            job.enqueue(action);
            return;
        }
        self.start(action, VecDeque::new());
    }

    fn start(&mut self, action: Action, pending: VecDeque<(Action, Instant)>) {
        if let Some(player) = &self.player {
            match Job::start(player.pid, action, pending) {
                Ok(job) => self.job = Some(job),
                Err(_) => self.result(Err("Не удалось запустить обработку команды.")),
            }
        }
    }

    fn result(&mut self, reply: Result<(), &'static str>) {
        if let Err(message) = reply {
            if self.window.as_ref().is_none_or(|window| window.minimized()) {
                self.tray.notify(message);
            }
            self.view.key_error = message.into();
            self.update();
        } else if !self.view.key_error.is_empty() {
            self.apply(None);
        }
    }

    fn update(&mut self) {
        if self.show_tray {
            let settings = self.view.settings;
            let status = if !self.view.connected {
                "Яндекс Музыка не запущена".to_owned()
            } else if !settings.any_enabled() {
                "Горячие клавиши выключены".to_owned()
            } else if self.view.recording.is_some() {
                "Запись сочетания".to_owned()
            } else if !self.view.key_error.is_empty() {
                "Проверьте настройки".to_owned()
            } else {
                let tip = Action::ALL
                    .into_iter()
                    .zip(settings.active_keys())
                    .filter_map(|(action, key)| {
                        let label = match action {
                            Action::Previous => "Назад",
                            Action::Next => "Вперёд",
                            _ => action.label(),
                        };
                        Some(format!("{label}  {}", key?))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if tip.encode_utf16().count() > 113 {
                    "Горячие клавиши включены".to_owned()
                } else {
                    tip
                }
            };
            self.tray.update(&format!("YaMusicBinder\n{status}"));
        }
        if let Some(window) = &self.window {
            window.update(&self.view);
        }
    }

    fn apply(&mut self, error: Option<String>) {
        if let Some(job) = &self.job
            && (self.player.as_ref().is_none_or(|p| p.pid != job.pid)
                || !self.view.settings.is_active(job.action)
                || self.view.recording.is_some())
        {
            job.cancel();
        }
        self.view.connected = self.player.is_some();
        self.show_tray |= self.view.connected;
        let conflict = if self.view.connected && self.view.recording.is_none() {
            self.hotkeys.bind(self.view.settings.active_keys())
        } else {
            self.hotkeys.release();
            None
        };
        self.view.key_error = error.or(conflict).unwrap_or_default();
        self.update();
    }

    fn read_mode(&mut self) {
        self.view.start_error.clear();
        match Startup::read() {
            Ok((mode, same)) => {
                self.view.mode = mode;
                if !same {
                    self.view.start_error="Путь к программе изменился. Выберите «Вручную» и включите автозапуск снова.".into();
                }
            }
            Err(error) => self.view.start_error = error.into(),
        }
    }

    fn show(&mut self) -> Result<(), String> {
        self.read_mode();
        self.show_tray = true;
        if self.window.is_none() {
            self.window = Some(Window::new(self.view.clone(), self.position)?);
        }
        self.update();
        if let Some(window) = &self.window {
            window.show();
        }
        Ok(())
    }

    fn record(&mut self, action: Option<Action>) {
        self.pressed = None;
        self.view.managing = false;
        self.view.recording = action;
        self.apply(None);
    }

    fn cancel(&mut self) {
        if self.view.recording.is_some() {
            self.record(None);
        } else if self.view.managing {
            self.view.managing = false;
            self.update();
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Handled => {}
            Event::Hide => {
                if let Some(window) = self.window.take() {
                    self.position = Some(window.position());
                }
                self.cancel();
            }
            Event::Cancel => self.cancel(),
            Event::Update => {
                self.cancel();
                if !platform::open_url(update::LATEST_RELEASE_URL) {
                    platform::alert(&format!(
                        "Не удалось открыть страницу обновления в браузере.\n\n{}",
                        update::LATEST_RELEASE_URL
                    ));
                }
            }
            Event::Manage => {
                self.view.managing = !self.view.managing;
                if self.view.recording.take().is_some() {
                    self.pressed = None;
                    self.apply(None);
                } else {
                    self.update();
                }
            }
            Event::Remove(action) => {
                let mut settings = self.view.settings;
                settings.present[action as usize] = false;
                self.save(settings);
            }
            Event::Add(action) => self.assign(action, self.view.settings.keys[action as usize]),
            Event::Toggle(action) => {
                let mut settings = self.view.settings;
                let i = action as usize;
                settings.enabled[i] = !settings.enabled[i];
                if settings.enabled[i]
                    && self.view.connected
                    && let Err(error) = self.hotkeys.enable(action, settings.keys[i])
                {
                    self.pressed = None;
                    self.view.recording = None;
                    self.apply(Some(error));
                    return;
                }
                self.save(settings);
            }
            Event::Record(action) => {
                self.record((self.view.recording != Some(action)).then_some(action))
            }
            Event::Special(action, shortcut) => {
                self.record(Some(action));
                self.assign(action, shortcut);
            }
            Event::Mode(mode) => {
                self.cancel();
                match mode.save() {
                    Ok(()) => self.read_mode(),
                    Err(error) => self.view.start_error = error.into(),
                }
                self.update();
            }
        }
    }

    fn save(&mut self, settings: Settings) {
        self.pressed = None;
        self.view.recording = None;
        if settings.save(&self.path).is_ok() {
            self.view.settings = settings;
            self.apply(None);
        } else {
            self.apply(Some("Не удалось сохранить настройки. Проверьте доступ к папке YaMusicBinder в LocalAppData.".into()));
        }
    }

    fn assign(&mut self, action: Action, key: Shortcut) {
        let next = self
            .view
            .settings
            .assign(action, key)
            .map_err(String::from)
            .and_then(|data| {
                if data.is_active(action) {
                    if self.view.connected {
                        self.hotkeys.enable(action, key)?;
                    } else {
                        self.hotkeys.check(key)?;
                    }
                }
                Ok(data)
            });
        match next {
            Ok(data) => self.save(data),
            Err(error) => {
                self.view.managing = false;
                self.view.recording = Some(action);
                self.apply(Some(error));
            }
        }
    }

    fn capture_key(&mut self, msg: &MSG) -> bool {
        let key = msg.wParam as u16;
        match msg.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let flags = held_modifiers();
                if (key == VK_TAB && matches!(flags, 0 | MOD_SHIFT))
                    || (key == VK_F4 && flags == MOD_ALT)
                {
                    self.record(None);
                    return false;
                }
                if key == VK_ESCAPE && flags == 0 {
                    self.record(None);
                } else if msg.lParam & (1 << 30) == 0 && !is_modifier(key) {
                    self.pressed.get_or_insert(Shortcut::new(flags, key));
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                if key == VK_SNAPSHOT {
                    self.pressed
                        .get_or_insert(Shortcut::new(held_modifiers(), key));
                }
                if let Some(action) = self.view.recording
                    && let Some(shortcut) = self.pressed.take_if(|k| k.key == key)
                {
                    self.assign(action, shortcut);
                }
            }
            _ => return false,
        }
        true
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
    }
}

#[cfg(test)]
#[path = "../tests/fixture/mod.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    #[ignore = "Requires Electron"]
    fn rapid_adjustments_are_ordered_and_stale_inputs_are_skipped() {
        use Action::*;
        use std::os::windows::io::AsHandle;
        let fixture = fixture::Fixture::new("bar");
        let mut app = App::new(PathBuf::new(), false).unwrap();
        app.player = Some(Player {
            pid: fixture.child.id(),
            process: fixture.child.as_handle().try_clone_to_owned().unwrap(),
        });
        app.view.settings.present.fill(true);
        for action in [
            VolumeUp,
            VolumeUp,
            VolumeUp,
            VolumeDown,
            SeekForward,
            SeekBackward,
        ] {
            app.send(action);
        }
        let job = app.job.as_mut().unwrap();
        job.pending
            .push_back((VolumeDown, Instant::now() - MAX_ADJUSTMENT_AGE));
        job.enqueue(PlayPause);
        job.enqueue(SeekBackward);
        app.view.settings.enabled[SeekBackward as usize] = false;
        fixture::wait_until(|| {
            app.monitor();
            app.job.is_none()
        });
        assert!(app.view.key_error.is_empty(), "{}", app.view.key_error);
        let expected = concat!(
            "ready\n",
            "player Управление громкостью 0.71\n",
            "player Управление громкостью 0.76\n",
            "player Управление громкостью 0.81\n",
            "player Управление громкостью 0.76\n",
            "player Управление таймкодом 40\n",
        );
        fixture::wait_until(|| fixture.events().len() >= expected.len());
        assert_eq!(fixture.events(), expected);
    }

    #[test]
    fn adding_an_action_with_a_reused_key_waits_for_a_new_shortcut() {
        let path = env::temp_dir().join(format!("YaMusicBinder.reuse.{}.json", std::process::id()));
        let mut app = App::new(path.clone(), false).unwrap();
        let original = Shortcut::new(MOD_ALT | MOD_SHIFT, VK_F22);
        app.view.settings.keys[0] = original;
        app.handle(Event::Manage);
        app.handle(Event::Remove(Action::Like));
        assert!(app.view.managing);
        assert!(!Settings::load(&path).unwrap().present[0]);
        app.handle(Event::Manage);
        app.handle(Event::Special(Action::Next, original));
        let saved = Settings::load(&path).unwrap();
        assert_eq!(saved.keys[3], original);

        app.handle(Event::Manage);
        app.handle(Event::Add(Action::Like));
        assert!(!app.view.managing);
        assert_eq!(app.view.recording, Some(Action::Like));
        assert!(!app.view.key_error.is_empty());
        app.handle(Event::Cancel);
        assert_eq!(app.view.recording, None);
        assert_eq!(app.view.settings, saved);
        assert_eq!(Settings::load(&path).unwrap(), saved);

        app.handle(Event::Manage);
        app.handle(Event::Add(Action::Like));
        let replacement = Shortcut::new(MOD_ALT | MOD_SHIFT, VK_F23);
        app.assign(Action::Like, replacement);
        assert_eq!(app.view.recording, None);
        assert!(app.view.key_error.is_empty());
        let restored = Settings::load(&path).unwrap();
        assert_eq!(restored.active_keys()[0], Some(replacement));
        assert_eq!(restored.active_keys()[3], Some(original));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn failed_removal_keeps_the_action_and_allows_retry() {
        let path = env::temp_dir().join(format!("YaMusicBinder.retry.{}.json", std::process::id()));
        fs::create_dir(&path).unwrap();
        let mut app = App::new(path.join("settings.json"), false).unwrap();
        let temporary = app.path.with_extension("json.tmp");
        fs::create_dir(&temporary).unwrap();
        app.handle(Event::Manage);
        app.handle(Event::Remove(Action::Previous));
        assert_eq!(app.view.settings, Settings::default());
        assert!(!app.view.key_error.is_empty());
        assert!(app.view.managing);
        fs::remove_dir(temporary).unwrap();
        app.handle(Event::Remove(Action::Previous));
        assert!(!app.view.settings.present[2]);
        assert!(app.view.key_error.is_empty());
        app.handle(Event::Hide);
        assert!(!app.view.managing);
        fs::remove_file(app.path.as_path()).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
