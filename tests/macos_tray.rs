//! Run on a Mac desktop with cargo test --release --test macos_tray -- --ignored.
#![cfg(target_os = "macos")]
use objc2_app_kit::{NSApplicationActivationPolicy as Policy, NSRunningApplication};
use std::{
    fs,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

struct TestApp(Child);
impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "opens temporary windows on an interactive macOS desktop"]
fn dock_follows_saved_tray_setting() {
    for (tray, expected) in [(true, Policy::Accessory), (false, Policy::Regular)] {
        let profile = tempfile::tempdir().unwrap();
        fs::write(
            profile.path().join("preferences.json"),
            format!(r#"{{"tray":{tray}}}"#),
        )
        .unwrap();
        let mut child = TestApp(
            Command::new(env!("CARGO_BIN_EXE_perekin"))
                .env("PEREKIN_DIR", profile.path())
                .env("PEREKIN_NO_UPDATE", "1")
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id() as i32;
        let start = Instant::now();
        loop {
            assert!(child.0.try_wait().unwrap().is_none());
            if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
                if app.isFinishedLaunching() && app.activationPolicy() == expected {
                    break;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "tray={tray}, expected {expected:?}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}
