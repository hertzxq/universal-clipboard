use super::style::*;
use crate::{link, preferences::Theme, update, App};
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
            if let Err(e) = self.preferences.save(&self.store) {
                self.notify(format!("Не удалось сохранить настройки · {e}"));
            }
            if !self.preferences.previews {
                self.previews = Default::default();
            }
            set_theme(ui.ctx(), self.preferences.theme);
        }
    }

    fn devices(&mut self, ui: &mut Ui, p: Palette) {
        if let Some(pair) = &self.pair {
            if let Some(ip) = pair.host {
                ui.label(format!("Адрес ПК    {ip}"));
            } else {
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
            }
            if self.confirm_reset {
                ui.label("Сбросить привязку и закрыть приложение? История останется.");
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Сбросить и выйти").color(p.danger))
                        .clicked()
                    {
                        match fs::remove_file(self.store.0.join("pair.json")) {
                            Ok(()) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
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
        } else {
            ui.colored_label(
                p.secondary,
                "Введите адрес и код из раздела «Устройства» в настройках ПК.",
            );
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.address)
                        .desired_width(160.)
                        .margin(8)
                        .hint_text(RichText::new("IPv4 компьютера").color(p.secondary)),
                );
                ui.add(
                    TextEdit::singleline(&mut self.secret)
                        .password(true)
                        .desired_width(f32::INFINITY)
                        .margin(8)
                        .hint_text(RichText::new("Код подключения").color(p.secondary)),
                );
            });
            if ui
                .add(primary(self.graphics.button(
                    Icon::Check,
                    "Связать и запомнить",
                    Color32::WHITE,
                )))
                .clicked()
            {
                if let Err(e) = self.pair() {
                    self.notify(e);
                }
            }
        }
    }
}
