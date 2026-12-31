use super::Login;
use crate::store::Result;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{env, ffi::OsString, fs, io, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsIconic, PostMessageW, SetForegroundWindow, ShowWindowAsync,
    SW_RESTORE, SW_SHOW, WM_PAINT,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            ShowWindow, SC_MINIMIZE, SW_HIDE, WM_CLOSE, WM_NCDESTROY, WM_SYSCOMMAND,
        },
    },
};
use winreg::{enums::*, RegKey};

// Older custom Windows shortcuts explicitly request the tray, independently
// of the installer's --autostart flag and the saved preference.
pub fn tray_shortcut() -> bool {
    env::args_os().any(|arg| arg == "--tray")
}

// Minimized windows may stop receiving eframe redraws. Handle the native
// command before that happens, and only while there is a working tray icon.
pub fn set_tray_commands(handle: isize, enabled: bool) {
    // SAFETY: called on the window thread. The subclass owns no Rust data.
    unsafe {
        if enabled {
            SetWindowSubclass(handle as HWND, Some(tray_proc), 1, 0);
        } else {
            RemoveWindowSubclass(handle as HWND, Some(tray_proc), 1);
        }
    }
}

unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_CLOSE || (msg == WM_SYSCOMMAND && wp as u32 & 0xfff0 == SC_MINIMIZE) {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(tray_proc), id);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

// This is the same per-user entry as the installer. Never add a second one.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Perekin";

fn entry(exe: &Path, background: bool) -> OsString {
    let mut value = OsString::from("\"");
    value.push(exe);
    value.push(if background { "\" --autostart" } else { "\"" });
    value
}

fn read(key: &RegKey, exe: &Path) -> Result<Login> {
    match key.get_value::<OsString, _>(NAME) {
        Ok(value) if value == entry(exe, true) => Ok(Login::On),
        Ok(value) if value == entry(exe, false) || value == exe => Ok(Login::Legacy),
        Ok(_) => Err("Автозапуск настроен для другой копии «Перекинь».".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Login::Off),
        Err(e) => Err(e.into()),
    }
}

pub fn login() -> Result<Login> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN) {
        Ok(key) => read(&key, &env::current_exe()?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Login::Off),
        Err(e) => Err(e.into()),
    }
}

fn write(key: &RegKey, exe: &Path, on: bool) -> Result<()> {
    let state = read(key, exe)?;
    if on {
        let value = entry(exe, true);
        if value.encode_wide().count() > 260 {
            return Err("Слишком длинный путь для автозапуска Windows.".into());
        }
        key.set_value(NAME, &value)?;
    } else if state != Login::Off {
        key.delete_value(NAME)?;
    }
    Ok(())
}

// Only invoked when the user explicitly enables background operation.
// Never opt into login or replace another installation's registration.
pub fn upgrade_legacy_login() -> Result<()> {
    if matches!(login(), Ok(Login::Legacy)) {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
        let exe = env::current_exe()?;
        if read(&key, &exe)? == Login::Legacy {
            write(&key, &exe, true)?;
        }
    }
    Ok(())
}

pub fn set_login(on: bool) -> Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    write(&key, &env::current_exe()?, on)
}

pub fn handle(cc: &eframe::CreationContext<'_>) -> Result<isize> {
    match cc.window_handle()?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get()),
        _ => Err("Не найдено окно Windows".into()),
    }
}

// Hidden windows may not get normal paint requests. Wake the owning UI thread
// for menu actions without accessing egui or changing visibility in a callback.
pub fn wake(handle: isize) {
    // SAFETY: only a scalar message to the root HWND, no borrowed pointers.
    unsafe { PostMessageW(handle as _, WM_PAINT, 0, 0) };
}

pub fn remember_window(root: &Path, handle: isize) {
    let _ = fs::write(
        root.join("running.window"),
        format!("{} {handle}", std::process::id()),
    );
}

// A second launch from the Start menu should restore the existing window.
pub fn activate_existing(root: &Path) -> Option<()> {
    let data = fs::read_to_string(root.join("running.window")).ok()?;
    let (pid, handle) = data.split_once(' ')?;
    let pid: u32 = pid.parse().ok()?;
    let hwnd = handle.parse::<isize>().ok()? as *mut _;
    let mut owner = 0;
    // SAFETY: confirm the handle still belongs to the original process before showing it.
    unsafe {
        if pid == 0 || GetWindowThreadProcessId(hwnd, &mut owner) == 0 || owner != pid {
            return None;
        }
        ShowWindowAsync(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
    Some(())
}

#[cfg(test)]
pub(super) fn check_legacy_login() -> Result<()> {
    let exe = env::current_exe()?;
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    assert_eq!(read(&key, &exe)?, Login::Off);
    key.set_value(NAME, &entry(&exe, false))?;
    assert_eq!(login()?, Login::Legacy);
    upgrade_legacy_login()?;
    assert_eq!(login()?, Login::On);
    set_login(false)?;
    assert_eq!(login()?, Login::Off);
    Ok(())
}

#[test]
fn quoted_startup_path_and_flag() {
    assert_eq!(
        entry(Path::new(r"C:\Рабочий ПК\Перекинь.exe"), true),
        r#""C:\Рабочий ПК\Перекинь.exe" --autostart"#
    );
}
