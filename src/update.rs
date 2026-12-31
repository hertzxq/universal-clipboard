use crate::store::Result;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use ed25519_dalek::{Signature, VerifyingKey};
use eframe::egui;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const RELEASES: &str = "https://github.com/hertzxq/universal-clipboard/releases";
pub const VERSION: &str = match option_env!("PEREKIN_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
const ASSET: &str = if cfg!(windows) {
    "Perekin-Windows.exe"
} else {
    "Perekin-Mac.zip"
};

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Manifest {
    version: String,
    windows: String,
    mac: String,
}

fn verified(bytes: &[u8], public: &str) -> Result<Manifest> {
    let env: Envelope = serde_json::from_slice(bytes)?;
    let msg = STANDARD.decode(env.payload)?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(public.trim())?
        .try_into()
        .map_err(|_| "Invalid public key")?;
    VerifyingKey::from_bytes(&key)?.verify_strict(
        &msg,
        &Signature::from_slice(&STANDARD.decode(env.signature)?)?,
    )?;
    let info: Manifest = serde_json::from_slice(&msg)?;
    let v = Version::parse(&info.version)?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err("Неизвестный формат версии".into());
    }
    Ok(info)
}
fn verify_file(file: &Path, expected: &str) -> Result<()> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(file)?, &mut hash)?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err("Контрольная сумма не совпала".into());
    }
    Ok(())
}
fn fetch(url: &str, out: &Path, limit: u64) -> Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(
            PathBuf::from(env::var_os("SystemRoot").ok_or("SystemRoot")?).join("System32/curl.exe"),
        );
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("/usr/bin/curl");
    let result = cmd
        .args([
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            "240",
            "--max-filesize",
            &limit.to_string(),
            "--output",
        ])
        .arg(out)
        .arg(url)
        .output()?;
    if !result.status.success() {
        return Err(format!("GitHub · curl {}", result.status.code().unwrap_or(-1)).into());
    }
    if out.metadata()?.len() > limit {
        return Err("Превышен размер файла".into());
    }
    Ok(())
}
struct Ready {
    version: String,
    digest: String,
    dir: tempfile::TempDir,
}
fn check() -> Result<Option<Ready>> {
    let dir = tempfile::tempdir()?;
    let json = dir.path().join("update.json");
    fetch(
        &format!("{RELEASES}/latest/download/update.json"),
        &json,
        16384,
    )?;
    let info = verified(&fs::read(json)?, include_str!("release.pub"))?;
    if Version::parse(&info.version)? <= Version::parse(VERSION)? {
        return Ok(None);
    }
    let digest = if cfg!(windows) {
        info.windows
    } else {
        info.mac
    };
    let file = dir.path().join(ASSET);
    fetch(
        &format!("{RELEASES}/download/v{}/{ASSET}", info.version),
        &file,
        160 * 1024 * 1024,
    )?;
    verify_file(&file, &digest)?;
    Ok(Some(Ready {
        version: info.version,
        digest,
        dir,
    }))
}

// Keep the previous install on the same volume until the new process starts.
fn swap(
    current: &Path,
    next: &Path,
    backup: &Path,
    start: impl FnOnce() -> io::Result<()>,
) -> Result<()> {
    fs::rename(current, backup)?;
    let res = fs::rename(next, current).and_then(|_| {
        start().inspect_err(|_| {
            let _ = fs::rename(current, next);
        })
    });
    if let Err(e) = res {
        fs::rename(backup, current)
            .map_err(|_| format!("Восстановите предыдущую версию из {}", backup.display()))?;
        return Err(e.into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn bundle(exe: &Path) -> Result<PathBuf> {
    let app = exe.ancestors().nth(3).ok_or("Запустите Perekin.app")?;
    if app.extension().is_none_or(|x| x != "app") || app.join("Contents/MacOS/perekin") != exe {
        return Err("Для обновления запустите Perekin.app".into());
    }
    Ok(app.to_owned())
}
fn install(ready: &Ready) -> Result<()> {
    let exe = env::current_exe()?;
    #[cfg(windows)]
    let current = exe.clone();
    #[cfg(target_os = "macos")]
    let current = bundle(&exe)?;
    let parent = current.parent().ok_or("Не найдена папка приложения")?;
    let dir = tempfile::Builder::new()
        .prefix(".perekin-update-")
        .tempdir_in(parent)?;
    let source = ready.dir.path().join(ASSET);
    let staged = dir.path().join(ASSET);
    fs::copy(source, &staged)?;
    verify_file(&staged, &ready.digest)?;
    #[cfg(windows)]
    let next = staged;
    #[cfg(target_os = "macos")]
    let next = {
        if !Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&staged)
            .arg(dir.path())
            .status()?
            .success()
        {
            return Err("Ошибка распаковки".into());
        }
        let app = dir.path().join("Perekin.app");
        if !Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&app)
            .status()?
            .success()
        {
            return Err("Ошибка подписи приложения".into());
        }
        app
    };
    let backup = dir.path().join("previous");
    let res = swap(&current, &next, &backup, || {
        let mut cmd = Command::new(&exe);
        cmd.args(
            env::args_os()
                .skip(1)
                .filter(|v| v != "--autostart" && v != "--tray"),
        )
        .env("PEREKIN_RESTART", "1");
        cmd.spawn().map(|_| ())
    });
    if res.is_err() && backup.exists() {
        let _ = dir.keep();
    }
    res
}

pub struct Updater {
    next: Instant,
    inbox: Option<mpsc::Receiver<Result<Option<Ready>>>>,
    ready: Option<Ready>,
    message: String,
}
impl Default for Updater {
    fn default() -> Self {
        Self {
            next: Instant::now(),
            inbox: None,
            ready: None,
            message: String::new(),
        }
    }
}
impl Updater {
    /// True only once a new process has started and the current one must exit.
    #[must_use]
    pub fn ui(&mut self, ui: &mut egui::Ui, settings: bool, busy: bool, auto: bool) -> bool {
        if env::var_os("PEREKIN_NO_UPDATE").is_some() {
            return false;
        }
        if let Some(result) = self.inbox.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.inbox = None;
            match result {
                Ok(Some(r)) => {
                    self.message = format!("Версия {} загружена", r.version);
                    self.ready = Some(r)
                }
                Ok(None) => self.message = "Установлена последняя версия".into(),
                Err(e) => self.message = format!("Проверка не удалась · {e}"),
            }
        }
        let mut installed = false;
        let mut manual = false;
        if self.ready.is_some() || settings {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("v{VERSION}"));
                if let Some(r) = &self.ready {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Обновить и перезапустить"))
                        .clicked()
                    {
                        match install(r) {
                            Ok(()) => installed = true,
                            Err(e) => self.message = format!("Ошибка установки · {e}"),
                        }
                    }
                    if busy {
                        ui.label("Завершите передачу или редактирование");
                    }
                } else if ui
                    .add_enabled(
                        self.inbox.is_none(),
                        egui::Button::new("Проверить обновления"),
                    )
                    .clicked()
                {
                    manual = true
                }
                ui.small(&self.message);
            });
        }
        if (manual || (auto && Instant::now() >= self.next))
            && self.inbox.is_none()
            && self.ready.is_none()
        {
            self.next = Instant::now() + Duration::from_secs(4 * 3600);
            self.message = "Проверяю и загружаю…".into();
            let (tx, rx) = mpsc::channel();
            self.inbox = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(check());
            });
        }
        installed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    #[test]
    fn signatures_and_hashes() -> Result<()> {
        let key = SigningKey::from_bytes(&crate::store::random());
        let msg = br#"{"version":"9.0.0","windows":"a","mac":"b"}"#;
        let mut doc = serde_json::json!({"payload":STANDARD.encode(msg),"signature":STANDARD.encode(key.sign(msg).to_bytes())});
        let public = URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
        assert_eq!(
            verified(doc.to_string().as_bytes(), &public)?.version,
            "9.0.0"
        );
        doc["payload"] = STANDARD.encode(b"other").into();
        assert!(verified(doc.to_string().as_bytes(), &public).is_err());
        let file = tempfile::NamedTempFile::new()?;
        fs::write(file.path(), msg)?;
        let digest = format!("{:x}", Sha256::digest(msg));
        verify_file(file.path(), &digest)?;
        fs::write(file.path(), "damaged")?;
        assert!(verify_file(file.path(), &digest).is_err());
        Ok(())
    }
    #[test]
    fn rollback_on_launch_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("current");
        let b = dir.path().join("next");
        let c = dir.path().join("previous");
        fs::write(&a, "old")?;
        fs::write(&b, "new")?;
        assert!(swap(&a, &b, &c, || Err(io::Error::other("test"))).is_err());
        assert_eq!(fs::read(&a)?, b"old");
        swap(&a, &b, &c, || Ok(()))?;
        assert_eq!(fs::read(&a)?, b"new");
        Ok(())
    }
    #[test]
    #[ignore = "requires a published release and internet"]
    fn live_release() -> Result<()> {
        let _ = check()?;
        Ok(())
    }
}
