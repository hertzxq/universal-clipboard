use super::style::*;
use crate::{desktop::Login, link, preferences::Theme, update, App};
use eframe::egui::*;
use std::{env, fs};

impl App {
    pub(super) fn preferences_page(&mut self, ui: &mut Ui, p: Palette) {
        let previous = self.preferences;
        ScrollArea::vertical()
            .id_salt("preferences")
            .show(ui, |ui| {
                p.panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading("Устройства");
                    self.devices(ui, p);
                });
                p.panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading("Запуск и работа в фоне");
                    self.background_settings(ui, p);
                });
                p.panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading("Оформление");
                    ui.horizontal(|ui| {
                        ui.label("Тема");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            segments(
                                ui,
                                p,
                                &mut self.preferences.theme,
                                &[
                                    (Theme::System, "Системная"),
                                    (Theme::Light, "Светлая"),
                                    (Theme::Dark, "Тёмная"),
                                ],
                            );
                        });
                    });
                    toggle(
                        ui,
                        p,
                        "Миниатюры изображений",
                        &mut self.preferences.previews,
                    );
                    toggle(ui, p, "Компактная история", &mut self.preferences.compact);
                });
                p.panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading("Обновления");
                    if env::var_os("PEREKIN_NO_UPDATE").is_some() {
                        ui.label(format!(
                            "Версия {} · Проверки отключены через PEREKIN_NO_UPDATE",
                            update::VERSION
                        ));
                    } else {
                        toggle(
                            ui,
                            p,
                            "Проверять автоматически",
                            &mut self.preferences.auto_update,
                        );
                        self.update_controls(ui);
                    }
                });
            });
        if previous != self.preferences {
            if let Err(e) = self.preferences.save(&self.root) {
                self.notify(format!("Не удалось сохранить настройки · {e}"));
            }
            if !self.preferences.previews {
                self.previews = Default::default();
            }
            set_theme(ui.ctx(), self.preferences.theme);
        }
    }

    fn background_settings(&mut self, ui: &mut Ui, p: Palette) {
        let icon = if cfg!(windows) {
            "Показывать значок в трее"
        } else {
            "Показывать только в строке меню"
        };
        let mut tray = self.preferences.tray;
        toggle(ui, p, icon, &mut tray);
        if tray != self.preferences.tray {
            match self.desktop.set_tray(tray) {
                Ok(()) => {
                    self.preferences.tray = tray;
                    #[cfg(windows)]
                    if tray {
                        if let Err(e) = crate::desktop::windows::upgrade_legacy_login() {
                            self.notify(format!("Не удалось обновить автозапуск · {e}"));
                        }
                    }
                }
                Err(e) => self.notify(format!("Не удалось изменить настройку · {e}")),
            }
        }
        let hint = if self.preferences.tray && cfg!(windows) {
            "Сворачивание и закрытие окна прячут его в трей. Для выхода выберите «Выйти» в меню значка."
        } else if self.preferences.tray {
            "При сворачивании и закрытии окна синхронизация продолжается. Чтобы открыть окно, нажмите на стрелки в строке меню."
        } else if cfg!(target_os = "macos") {
            "Включите, чтобы убрать значок из Dock и продолжать синхронизацию при закрытом окне."
        } else {
            "Включите, чтобы синхронизация продолжалась после закрытия окна."
        };
        ui.colored_label(p.secondary, hint);
        ui.separator();

        let state = self.desktop.login();
        let label = if cfg!(windows) {
            "Запускать при входе в Windows"
        } else {
            "Запускать при входе в macOS"
        };
        match state {
            Err(e) => {
                ui.label(label);
                ui.colored_label(p.secondary, e);
            }
            #[cfg(target_os = "macos")]
            Ok(Login::Approval) => {
                ui.label(label);
                ui.colored_label(
                    p.secondary,
                    "Разрешите запуск «Перекинь» в настройках macOS.",
                );
                if ui.button("Открыть «Объекты входа»").clicked() {
                    crate::desktop::approval_settings();
                }
            }
            Ok(current) => {
                let mut on = current != Login::Off;
                toggle(ui, p, label, &mut on);
                if on != (current != Login::Off) {
                    if let Err(e) = self.desktop.set_login(on) {
                        self.notify(format!("Не удалось изменить автозапуск · {e}"));
                    }
                }
                if on {
                    ui.colored_label(
                        p.secondary,
                        if self.preferences.tray {
                            "При входе приложение запустится в фоне."
                        } else {
                            "При входе откроется окно приложения."
                        },
                    );
                }
            }
        }
    }

    fn devices(&mut self, ui: &mut Ui, p: Palette) {
        if self.computers.is_some() {
            self.computer_settings(ui, p);
        } else if let Some(pair) = &self.pair {
            ui.colored_label(
                p.secondary,
                "Введите эти данные на Mac. Никому не показывайте код.",
            );
            ui.monospace(format!(
                "IPv4    {}",
                link::local_ip()
                    .map(|x| x.to_string())
                    .unwrap_or("см. ipconfig".into())
            ));
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&pair.code);
                if ui.button("Копировать код").clicked() {
                    ui.ctx().copy_text(pair.code.clone());
                }
            });
            if self.confirm_reset {
                ui.label("Сбросить привязку и закрыть приложение? История останется.");
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Сбросить и выйти").color(p.danger))
                        .clicked()
                    {
                        match fs::remove_file(self.store.0.join("pair.json")) {
                            Ok(()) => self.desktop.quit(ui.ctx()),
                            Err(e) => self.notify(e),
                        }
                    }
                    if ui.button("Отмена").clicked() {
                        self.confirm_reset = false;
                    }
                });
            } else if ui
                .button(RichText::new("Сбросить привязку…").color(p.danger))
                .clicked()
            {
                self.confirm_reset = true;
            }
        }
    }
    fn computer_settings(&mut self, ui: &mut Ui, p: Palette) {
        let mac = self.computers.as_mut().unwrap();
        let mut book = mac.book.clone();
        if let Some(index) = mac.edit {
            let current = book.devices.get(index);
            let editing = current.is_some_and(|d| d.pair.is_some());
            if mac.forget == Some(index) {
                ui.label(format!(
                    "Отвязать «{}»? История останется на Mac.",
                    book.devices[index].name
                ));
                let mut forget = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    forget = ui
                        .button(RichText::new("Отвязать ПК").color(p.danger))
                        .clicked();
                    cancel = ui.button("Отмена").clicked();
                });
                if cancel {
                    mac.forget = None;
                }
                if forget {
                    book.devices[index].pair = None;
                    match self.apply_book(book, true) {
                        Ok(()) => self.close_editor(),
                        Err(e) => self.notify(e),
                    }
                }
                return;
            }
            ui.colored_label(
                p.secondary,
                if editing {
                    "Название видно только на этом Mac. Код и история сохранятся."
                } else if current.is_none() {
                    "У нового ПК будет отдельная история. Введите адрес и код из настроек ПК."
                } else {
                    "Введите адрес и код из настроек ПК. С этим ПК будет связана текущая история."
                },
            );
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut mac.name)
                        .margin(8)
                        .desired_width(185.)
                        .char_limit(32)
                        .hint_text("Название ПК"),
                );
                ui.add(
                    TextEdit::singleline(&mut self.address)
                        .margin(8)
                        .desired_width(f32::INFINITY)
                        .hint_text("IPv4 компьютера"),
                );
            });
            if !editing {
                ui.add(
                    TextEdit::singleline(&mut self.secret)
                        .margin(8)
                        .desired_width(f32::INFINITY)
                        .password(true)
                        .hint_text("Код подключения"),
                );
            }
            let mut save = false;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                let label = if editing {
                    "Сохранить"
                } else {
                    "Связать и запомнить"
                };
                save = ui
                    .add(primary(self.graphics.button(
                        Icon::Check,
                        label,
                        Color32::WHITE,
                    )))
                    .clicked();
                cancel = ui.button("Отмена").clicked();
                if editing
                    && ui
                        .button(RichText::new("Отвязать ПК…").color(p.danger))
                        .clicked()
                {
                    mac.forget = Some(index);
                }
            });
            if cancel {
                self.close_editor();
            }
            if save {
                if let Err(e) = self.bind_device(index) {
                    self.notify(e);
                }
            }
            return;
        }
        let many = book.devices.len() > 1;
        let mut change = false;
        let mut open = false;
        for (index, device) in book.devices.iter().enumerate() {
            let active = book.active == index;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - 245.);
                    ui.spacing_mut().item_spacing.y = 3.;
                    let label = RichText::new(&device.name)
                        .font(bold(15.))
                        .color(if active { p.accent } else { p.text });
                    ui.add(Label::new(label).truncate())
                        .on_hover_text(&device.name);
                    let ip = device
                        .pair
                        .as_ref()
                        .and_then(|pair| pair.host)
                        .map(|ip| ip.to_string())
                        .unwrap_or("Без привязки".into());
                    ui.label(RichText::new(ip).color(p.secondary).size(13.));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(if device.pair.is_some() {
                            "Изменить"
                        } else {
                            "Связать"
                        })
                        .clicked()
                    {
                        mac.edit = Some(index);
                        mac.name = device.name.clone();
                        self.address = device
                            .pair
                            .as_ref()
                            .and_then(|pair| pair.host)
                            .map(|ip| ip.to_string())
                            .unwrap_or_default();
                        self.secret.clear();
                    }
                    if active {
                        ui.colored_label(p.accent, "Выбран");
                    } else if ui
                        .button("Открыть")
                        .on_hover_text("Выбрать вручную и отключить автопереключение")
                        .clicked()
                    {
                        book.active = index;
                        book.auto = false;
                        change = true;
                        open = true;
                    }
                });
            });
        }
        if many {
            ui.separator();
            let auto = book.auto;
            toggle(ui, p, "Автопереключение между ПК", &mut book.auto);
            change |= book.auto != auto;
            let help = if book.auto {
                "Mac выбирает доступный ПК. Без связи открыта последняя история. Кнопка «Открыть» переключает вручную и отключает автоматический выбор."
            } else {
                "Синхронизируется только выбранный ПК. У каждого компьютера своя история."
            };
            ui.colored_label(p.secondary, help);
        }
        if ui
            .button(RichText::new("+  Добавить ПК").color(p.accent))
            .clicked()
        {
            mac.edit = Some(book.devices.len());
            mac.name = if !many {
                "Рабочий ПК".into()
            } else {
                String::new()
            };
            self.address.clear();
            self.secret.clear();
        }
        if change {
            match self.apply_book(book, true) {
                Ok(()) => self.settings = !open,
                Err(e) => self.notify(e),
            }
        }
    }
}
