//! Exercise a real Windows executable replacement without touching the installed app.
#![cfg(windows)]
#![allow(dead_code)]
#[path = "../src/store.rs"]
mod store;

mod updater {
    pub fn exercise() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let exe = env::current_exe()?;
        let dest = dir.path().join(ASSET);
        fs::copy(&exe, &dest)?;
        let digest = format!("{:x}", Sha256::digest(fs::read(&dest)?));
        install(&Ready {
            version: "9.0.0".into(),
            digest,
            dir,
        })
    }

    include!("../src/update.rs");
}

#[test]
fn replace_running_copy() -> store::Result<()> {
    use std::{env, fs, process::Command, thread, time::Duration};
    // Only the disposable copy inside a test directory may attempt the swap.
    let exe = env::current_exe()?;
    if exe.file_name().unwrap() == "perekin-disposable.exe" {
        let marker = exe.with_extension("ok");
        if env::var_os("PEREKIN_RESTART").is_some() {
            fs::write(marker, "restarted")?;
            return Ok(());
        }
        return updater::exercise();
    }
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("perekin-disposable.exe");
    fs::copy(exe, &copy)?;
    let result = Command::new(&copy)
        .env_remove("PEREKIN_RESTART")
        .args(["--exact", "replace_running_copy"])
        .output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    for _ in 0..100 {
        if copy.with_extension("ok").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(fs::read_to_string(copy.with_extension("ok"))?, "restarted");
    Ok(())
}
