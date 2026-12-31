//! Run on an interactive Windows desktop with cargo test --release --test windows_tray -- --ignored.
#![cfg(windows)]
use std::{
    fs,
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SC_MINIMIZE, WM_CLOSE,
        WM_SYSCOMMAND,
    },
};

struct TestApp(Child);
impl Drop for TestApp {
    fn drop(&mut self) {
        // Only terminate the disposable test instance, never the installed app.
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn launch(dir: &Path, args: &[&str]) -> TestApp {
    let child = Command::new(env!("CARGO_BIN_EXE_perekin"))
        .env("PEREKIN_DIR", dir)
        .env("PEREKIN_NO_UPDATE", "1")
        .arg("--client")
        .args(args)
        .spawn()
        .unwrap();
    TestApp(child)
}

fn wait(label: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timeout: {label}"
        );
        thread::sleep(Duration::from_millis(80));
    }
}

#[test]
#[ignore = "requires Windows Explorer and an interactive desktop"]
fn tray_lifecycle() {
    let profile = tempfile::tempdir().unwrap();
    fs::write(
        profile.path().join("pair.json"),
        r#"{"devices":[{"name":"Test","folder":"","pair":null}],"active":0,"auto":false}"#,
    )
    .unwrap();
    let mut app = launch(profile.path(), &["--tray"]);
    let window = profile.path().join("running.window");
    wait("main window", || {
        window.exists() && fs::metadata(&window).unwrap().len() > 0
    });
    let data = fs::read_to_string(window).unwrap();
    let (_, handle) = data.split_once(' ').unwrap();
    let hwnd = handle.parse::<isize>().unwrap() as HWND;
    unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        assert_eq!(owner, app.0.id());
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(IsWindowVisible(hwnd), 0, "startup must be hidden");
        let mut silent = launch(profile.path(), &["--tray"]);
        wait("duplicate login", || silent.0.try_wait().unwrap().is_some());
        assert_eq!(IsWindowVisible(hwnd), 0);
        let restore = || {
            let mut second = launch(profile.path(), &[]);
            wait("second instance exits", || {
                second.0.try_wait().unwrap().is_some()
            });
            wait("restore", || IsWindowVisible(hwnd) != 0);
        };
        restore();
        PostMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
        wait("minimize to tray", || IsWindowVisible(hwnd) == 0);
        restore();
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        wait("close to tray", || IsWindowVisible(hwnd) == 0);
        assert!(app.0.try_wait().unwrap().is_none());
    }
}
