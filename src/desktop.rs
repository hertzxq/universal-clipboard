//! The tray, its callbacks and login registration belong to this computer,
//! independent of the active history. Only an actual tray may intercept Close.
#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "macos")]
use mac as platform;
#[cfg(windows)]
use windows as platform;

use crate::{store::Result, App};
use eframe::egui::{Context, ViewportCommand};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Login {
    On,
    Off,
    #[cfg(windows)]
    Legacy,
    #[cfg(target_os = "macos")]
    Approval,
}

#[cfg(target_os = "macos")]
pub use mac::approval_settings;

#[derive(PartialEq, Debug)]
enum Action {
    Show,
    Settings,
    Quit,
}

fn tray_icon() -> Result<Icon> {
    #[cfg(target_os = "macos")]
    let image = image::load_from_memory(include_bytes!("../assets/menu-bar.png"))?;
    #[cfg(windows)]
    let image = image::load_from_memory(include_bytes!("../assets/window.png"))?.thumbnail(32, 32);
    Ok(Icon::from_rgba(
        image.to_rgba8().into_raw(),
        image.width(),
        image.height(),
    )?)
}

fn create_tray() -> Result<TrayIcon> {
    let menu = Menu::with_items(&[
        &MenuItem::with_id("show", "Открыть Перекинь", true, None),
        &MenuItem::with_id("settings", "Настройки…", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Выйти", true, None),
    ])?;
    let builder = TrayIconBuilder::new()
        .with_tooltip("Перекинь")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(cfg!(target_os = "macos"));
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(tray_icon()?);
    #[cfg(windows)]
    let builder = builder.with_icon(tray_icon()?);
    Ok(builder.build()?)
}

pub struct Desktop {
    tray: Option<TrayIcon>,
    actions: mpsc::Receiver<Action>,
    hide_on_start: bool,
    quitting: bool,
    login: Option<(Instant, std::result::Result<Login, String>)>,
    #[cfg(windows)]
    hwnd: isize,
    #[cfg(target_os = "macos")]
    window: mac::MainWindow,
}

impl Desktop {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        root: &std::path::Path,
        fresh: bool,
    ) -> Result<Self> {
        let (tx, actions) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        #[cfg(windows)]
        let hwnd = windows::handle(cc)?;
        #[cfg(windows)]
        windows::remember_window(root, hwnd);
        #[cfg(target_os = "macos")]
        let _ = root;
        // Native handlers are process-wide. Install them once, never on toggles.
        let send = move |action| {
            if tx.send(action).is_ok() {
                ctx.request_repaint();
                #[cfg(windows)]
                windows::wake(hwnd);
            }
        };
        let menu = send.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
            "show" => menu(Action::Show),
            "settings" => menu(Action::Settings),
            "quit" => menu(Action::Quit),
            _ => {}
        }));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if cfg!(windows)
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: tray_icon::MouseButton::Left,
                        button_state: tray_icon::MouseButtonState::Up,
                        ..
                    }
                )
            {
                send(Action::Show);
            }
        }));
        let login = std::env::args_os().any(|v| v == "--autostart");
        #[cfg(windows)]
        let login = login || windows::tray_shortcut();
        #[cfg(target_os = "macos")]
        let login = login || mac::launched_at_login();
        Ok(Self {
            tray: None,
            actions,
            hide_on_start: login && !fresh,
            quitting: false,
            login: None,
            #[cfg(windows)]
            hwnd,
            #[cfg(target_os = "macos")]
            window: mac::MainWindow::new(cc)?,
        })
    }

    pub fn set_tray(&mut self, enabled: bool) -> Result<()> {
        // Keep at least one entry point available throughout a live toggle.
        let new_icon = (enabled && self.tray.is_none())
            .then(create_tray)
            .transpose()?;
        #[cfg(target_os = "macos")]
        self.window.menu_only(enabled)?;
        #[cfg(windows)]
        if self.tray.is_some() != enabled {
            windows::set_tray_commands(self.hwnd, enabled);
        }
        if !enabled || new_icon.is_some() {
            self.tray = new_icon;
        }
        Ok(())
    }

    pub fn login(&mut self) -> std::result::Result<Login, String> {
        if self
            .login
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(2))
        {
            self.login = Some((Instant::now(), platform::login().map_err(|e| e.to_string())));
        }
        self.login.as_ref().unwrap().1.clone()
    }

    pub fn set_login(&mut self, on: bool) -> Result<()> {
        self.login = None;
        platform::set_login(on)
    }

    pub fn quit(&mut self, ctx: &Context) {
        self.quitting = true;
        #[cfg(windows)]
        windows::set_tray_commands(self.hwnd, false);
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
        #[cfg(windows)]
        windows::wake(self.hwnd);
    }
}

impl App {
    pub fn desktop_events(&mut self, ctx: &Context) {
        if self.desktop.quitting {
            return;
        }
        let close = ctx.input(|i| i.viewport().close_requested());
        let startup = std::mem::take(&mut self.desktop.hide_on_start);
        if self.desktop.tray.is_none() {
            return;
        }
        if close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let mut hide = close || startup;
        #[cfg(target_os = "macos")]
        {
            hide |= self.desktop.window.hide_requested(ctx);
        }
        while let Ok(action) = self.desktop.actions.try_recv() {
            if action == Action::Quit {
                self.desktop.quit(ctx);
                return;
            }
            // A menu action wins over a pending minimize in the same frame.
            hide = false;
            #[cfg(target_os = "macos")]
            self.desktop.window.show();
            #[cfg(windows)]
            {
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            if action == Action::Settings {
                if self.draft.is_some() || self.remove.is_some() {
                    self.notify("Сначала завершите действие в открытом окне");
                } else {
                    self.preview = None;
                    self.settings = true;
                    self.desktop.login = None;
                }
            }
        }
        if hide {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_artwork_is_valid() -> Result<()> {
        tray_icon()?;
        Ok(())
    }

    // Never register a test executable on a developer's computer. This test is
    // selected explicitly by the release workflow on fresh hosted runners.
    #[test]
    #[ignore = "changes a disposable GitHub runner's login items"]
    fn hosted_login_roundtrip() -> Result<()> {
        use std::env;
        assert_eq!(env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert_eq!(
            env::var("RUNNER_ENVIRONMENT").as_deref(),
            Ok("github-hosted")
        );
        #[cfg(target_os = "macos")]
        assert!(env::current_exe()?.ends_with("PerekinLoginTest.app/Contents/MacOS/perekin"));
        assert_eq!(platform::login()?, Login::Off);
        platform::set_login(true)?;
        let registered = platform::login();
        platform::set_login(false)?;
        assert_eq!(registered?, Login::On);
        assert_eq!(platform::login()?, Login::Off);
        #[cfg(windows)]
        {
            // The installer's previous format must remain selectable and
            // become background-capable when the user turns the tray on.
            windows::check_legacy_login()?;
            drop(create_tray()?);
            drop(create_tray()?);
        }
        Ok(())
    }
}
