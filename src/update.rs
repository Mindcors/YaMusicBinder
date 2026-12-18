mod github;

use semver::Version;
use serde::Deserialize;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LATEST_RELEASE_URL: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");
const RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

fn is_newer(body: &[u8], current: &str) -> Option<bool> {
    let release: Release = serde_json::from_slice(body).ok()?;
    let tag = release.tag_name.trim();
    let latest = Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(tag)).ok()?;
    let current = Version::parse(current).ok()?;
    Some(latest.pre.is_empty() && latest.cmp_precedence(&current).is_gt())
}

fn check() -> Option<bool> {
    is_newer(&github::latest_release()?, VERSION)
}

pub struct Check {
    pub worker: Option<JoinHandle<Option<bool>>>,
    next_attempt: Option<Instant>,
}

impl Check {
    pub fn new() -> Self {
        Self {
            worker: None,
            next_attempt: Some(Instant::now()),
        }
    }

    pub fn retry_at(&self) -> Option<Instant> {
        self.next_attempt.filter(|_| self.worker.is_none())
    }

    pub fn poll(&mut self) -> bool {
        self.poll_with(Instant::now(), check)
    }

    fn poll_with(&mut self, now: Instant, request: fn() -> Option<bool>) -> bool {
        if let Some(worker) = self.worker.take_if(|w| w.is_finished())
            && let Ok(Some(available)) = worker.join()
        {
            self.next_attempt = None;
            return available;
        }
        if self.retry_at().is_some_and(|at| now >= at) {
            self.next_attempt = Some(now + RETRY_INTERVAL);
            self.worker = thread::Builder::new().spawn(request).ok();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_stable_release_is_an_update() {
        for (tag, installed, expected) in [
            ("1.1.1", "1.1.0", true),
            ("v1.1.10", "1.1.9", true),
            ("1.2.0", "1.1.10", true),
            ("2.0.0", "1.9.9", true),
            ("1.1.0", "1.1.0", false),
            ("1.1.0+build", "1.1.0", false),
            ("v1.0.9", "1.1.0", false),
            ("1.2.0-rc.1", "1.1.0", false),
        ] {
            let body = format!(r#"{{"tag_name":"{tag}"}}"#);
            assert_eq!(
                is_newer(body.as_bytes(), installed),
                Some(expected),
                "{tag}"
            );
        }
    }

    #[test]
    fn missing_or_invalid_release_data_is_a_failed_check() {
        for body in [
            "",
            "{}",
            r#"{"tag_name":"latest"}"#,
            r#"{"tag_name":"1.1"}"#,
        ] {
            assert_eq!(is_newer(body.as_bytes(), VERSION), None);
        }
    }

    #[test]
    fn retries_every_five_minutes_until_the_first_success() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        for available in [false, true] {
            let mut updates = Check::new();
            let mut now = Instant::now();
            let wait = |updates: &Check| {
                let handle = updates.worker.as_ref().unwrap().as_raw_handle();
                assert_eq!(unsafe { WaitForSingleObject(handle, 5000) }, WAIT_OBJECT_0);
            };
            for _ in 0..2 {
                assert!(!updates.poll_with(now, || None));
                assert_eq!(updates.retry_at(), None);
                wait(&updates);
                assert!(!updates.poll_with(now, || None));
                now += Duration::from_secs(300);
                assert_eq!(updates.retry_at(), Some(now));
                assert!(!updates.poll_with(now - Duration::from_secs(1), || None));
                assert!(updates.worker.is_none());
            }
            let success = if available {
                || Some(true)
            } else {
                || Some(false)
            };
            assert!(!updates.poll_with(now, success));
            wait(&updates);
            assert_eq!(updates.poll_with(now, success), available);
            assert_eq!(updates.retry_at(), None);
            assert!(!updates.poll_with(now + Duration::from_secs(600), success));
            assert!(updates.worker.is_none());
        }
    }

    #[test]
    #[ignore = "Requires access to GitHub Releases"]
    fn latest_release_on_github_has_a_version() {
        assert!(check().is_some());
    }
}
