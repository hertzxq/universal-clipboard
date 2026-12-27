//! AppKit calls stay on the main thread, alongside winit's event loop.
use super::Login;
use crate::store::Result;
use objc2::{available, rc::Retained, MainThreadMarker};
use objc2_app_kit::NSApplication;
use objc2_foundation::NSAppleEventManager;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn launched_at_login() -> bool {
    // winit creates the app during applicationDidFinishLaunching. The Apple event
    // is only available here, before the first redraw.
    NSAppleEventManager::sharedAppleEventManager()
        .currentAppleEvent()
        .filter(|e| e.eventID() == u32::from_be_bytes(*b"oapp"))
        .and_then(|e| e.paramDescriptorForKeyword(u32::from_be_bytes(*b"prdt")))
        .is_some_and(|d| d.enumCodeValue() == u32::from_be_bytes(*b"lgit"))
}

pub fn hide() {
    // Hide the application instead of ordering its only window out. Clicking
    // the Dock icon can then bring it back even without using the status menu.
    // eframe orders the window front at the end of the first render, so
    // dispatch after that render, also for automatic launches.
    dispatch2::DispatchQueue::main().exec_async(|| application().hide(None));
}

pub fn show() {
    application().unhide(None);
}

fn application() -> Retained<NSApplication> {
    NSApplication::sharedApplication(MainThreadMarker::new().expect("AppKit main thread"))
}

fn service() -> Result<Retained<SMAppService>> {
    if !available!(macos = 13.0) {
        return Err(
            "До macOS 13 добавьте приложение в объекты входа в системных настройках.".into(),
        );
    }
    let exe = std::env::current_exe()?;
    if exe
        .ancestors()
        .nth(3)
        .is_none_or(|p| p.extension().is_none_or(|x| x != "app"))
    {
        return Err("Для автозапуска откройте Perekin.app из «Программ».".into());
    }
    // SAFETY: the service exists on macOS 13+, checked above, for this bundle.
    Ok(unsafe { SMAppService::mainAppService() })
}

pub fn login() -> Result<Login> {
    let service = service()?;
    // SAFETY: the retained, available main-app service is valid for this call.
    match unsafe { service.status() } {
        SMAppServiceStatus::Enabled => Ok(Login::On),
        // A recently installed or replaced bundle may have no service record
        // yet. Keep registration available and report any error it returns.
        SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound => Ok(Login::Off),
        SMAppServiceStatus::RequiresApproval => Ok(Login::Approval),
        _ => Err("macOS не нашла приложение. Откройте Perekin.app из «Программ».".into()),
    }
}

pub fn set_login(on: bool) -> Result<()> {
    let service = service()?;
    // SAFETY: only the current app's own login item is edited, on explicit user action.
    let result = unsafe {
        if on {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    result.map_err(|error| error.localizedDescription().to_string())?;
    if on && login()? == Login::Off {
        return Err("Откройте Perekin.app из «Программ» и повторите попытку.".into());
    }
    Ok(())
}

pub fn approval_settings() {
    if available!(macos = 13.0) {
        // SAFETY: this method is available on macOS 13 and newer.
        unsafe { SMAppService::openSystemSettingsLoginItems() };
    }
}
