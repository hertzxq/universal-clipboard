//! AppKit calls stay on the main thread, alongside winit's event loop.
use super::Login;
use crate::store::Result;
use objc2::{
    available,
    rc::Retained,
    runtime::{AnyObject, Sel},
    sel, MainThreadMarker,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy as Policy, NSView, NSWindow, NSWindowButton,
};
use objc2_foundation::NSAppleEventManager;
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub fn launched_at_login() -> bool {
    // winit creates the app during applicationDidFinishLaunching. The Apple event
    // is only available here, before the first redraw.
    NSAppleEventManager::sharedAppleEventManager()
        .currentAppleEvent()
        .filter(|e| e.eventID() == u32::from_be_bytes(*b"oapp"))
        .and_then(|e| e.paramDescriptorForKeyword(u32::from_be_bytes(*b"prdt")))
        .is_some_and(|d| d.enumCodeValue() == u32::from_be_bytes(*b"lgit"))
}

struct ButtonAction {
    target: Option<Retained<AnyObject>>,
    action: Option<Sel>,
}

pub struct MainWindow {
    window: Retained<NSWindow>,
    original: Option<ButtonAction>,
    after_restore: Option<AfterRestore>,
}

enum AfterRestore {
    Hide,
    Show,
}

impl MainWindow {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let handle = cc.window_handle()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err("Не найдено окно macOS".into());
        };
        // SAFETY: AppKit's handle is the root NSView. We borrow it on the
        // main thread during creation and keep only its retained NSWindow.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let window = view.window().ok_or("Не найдено главное окно")?;
        Ok(Self {
            window,
            original: None,
            after_restore: None,
        })
    }

    pub fn menu_only(&mut self, enabled: bool) -> Result<()> {
        // LSUIElement prevents a temporary Dock icon on launch. Promote to
        // Regular whenever there is no working status item.
        let app = application();
        let policy = if enabled {
            Policy::Accessory
        } else {
            Policy::Regular
        };
        let visible = self.window.isVisible();
        if app.activationPolicy() != policy && !app.setActivationPolicy(policy) {
            return Err("Не удалось изменить отображение в Dock".into());
        }
        if let Some(button) = self
            .window
            .standardWindowButton(NSWindowButton::MiniaturizeButton)
        {
            if enabled && self.original.is_none() {
                self.original = Some(ButtonAction {
                    target: button.target(),
                    action: button.action(),
                });
                // SAFETY: orderOut: is an NSWindow action accepting the sender.
                // Unlike miniaturize:, it never creates a thumbnail in the Dock.
                unsafe {
                    button.setTarget(Some(&self.window));
                    button.setAction(Some(sel!(orderOut:)));
                }
            } else if !enabled {
                if let Some(old) = self.original.take() {
                    // SAFETY: restore the target and selector from this very button.
                    unsafe {
                        button.setTarget(old.target.as_deref());
                        button.setAction(old.action);
                    }
                }
            }
        }
        if visible {
            self.show();
        }
        Ok(())
    }

    pub fn show(&mut self) {
        let app = application();
        app.unhide(None);
        if self.window.isMiniaturized() {
            self.after_restore = Some(AfterRestore::Show);
            self.window.deminiaturize(None);
        } else {
            self.after_restore = None;
        }
        self.window.makeKeyAndOrderFront(None);
        if available!(macos = 14.0) {
            app.activate();
        } else {
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }

    pub fn hide_requested(&mut self, ctx: &eframe::egui::Context) -> bool {
        use eframe::egui::{Key, Modifiers};
        // Other system actions (such as a title-bar double click) can bypass
        // the button. AppKit restores asynchronously. Ordering the window
        // out before that finishes makes it reappear after the animation.
        if self.window.isMiniaturized() {
            if self.after_restore.is_none() {
                self.after_restore = Some(AfterRestore::Hide);
                self.window.deminiaturize(None);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return false;
        }
        if matches!(self.after_restore.take(), Some(AfterRestore::Hide)) {
            return true;
        }
        ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::M) || i.consume_key(Modifiers::COMMAND, Key::W)
        })
    }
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
