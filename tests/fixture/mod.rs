use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub struct Fixture {
    folder: PathBuf,
    pub child: Child,
}

impl Fixture {
    pub fn new(layout: &str) -> Self {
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

    pub fn events(&self) -> String {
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

pub fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(7), "Event timeout");
        thread::sleep(Duration::from_millis(15));
    }
}
