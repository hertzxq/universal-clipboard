mod quick_look;
mod settings;
mod style;

use crate::{media::Kind, size, App, Item};
use eframe::egui::*;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use style::*;
pub use style::{configure, Graphics};

impl App {
    pub fn show(&mut self, ctx: &Context) {
        let p = Palette::new(ctx.theme() == Theme::Dark);
        let modal = self.draft.is_some() || self.remove.is_some();
        if self.settings && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.settings = false;
            self.confirm_reset = false;
            self.close_editor();
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                self.header(ui, p);
                if self.settings {
                    self.preferences_page(ui, p);
                } else {
                    self.update_controls(ui);
                    self.transfer(ui, p);
                    self.history(ui, p);
                }
            });
        if modal {
            self.dialog(ctx, p);
        }
        self.feedback(ctx, p);
    }

    fn header(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            if self.settings {
                if self
                    .graphics
                    .tool(ui, Icon::Back, "К истории", p.accent)
                    .clicked()
                {
                    self.settings = false;
                    self.confirm_reset = false;
                    self.close_editor();
                }
                ui.label(RichText::new("Настройки").font(bold(22.)));
            } else {
                ui.image((self.graphics.mark.id(), Vec2::splat(34.)));
                ui.label(RichText::new("Перекинь").font(bold(22.)));
                if let Some(mac) = &self.computers {
                    if mac.book.devices.len() > 1 {
                        let name = &mac.book.devices[mac.book.active].name;
                        let button = Button::new(RichText::new(name).color(p.accent))
                            .fill(p.tint)
                            .stroke(Stroke::NONE)
                            .truncate();
                        let width = (ui.available_width() - 272.).clamp(116., 160.);
                        if ui
                            .add_sized([width, 30.], button)
                            .on_hover_text(format!("История · {name}"))
                            .clicked()
                        {
                            self.settings = true;
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.settings
                    && ui
                        .add(self.graphics.button(Icon::Settings, "Настройки", p.text))
                        .clicked()
                {
                    self.settings = true;
                }
                let (msg, last) = self.status.lock().unwrap().clone();
                let (label, color) = if self.pair.is_none() {
                    ("Нет привязки", p.secondary)
                } else if last.elapsed() > Duration::from_secs(12) || msg.starts_with("Нет связи")
                {
                    ("Нет связи", p.secondary)
                } else if msg == "Синхронизировано" {
                    (
                        if ui.available_width() < 165. {
                            "На связи"
                        } else {
                            "Синхронизировано"
                        },
                        p.green,
                    )
                } else {
                    (msg.as_str(), p.accent)
                };
                ui.add_space(6.);
                ui.label(RichText::new(label).size(13.5).color(p.secondary))
                    .on_hover_text(if label == "Нет связи" {
                        "История доступна офлайн. Подключение повторится автоматически."
                    } else {
                        label
                    });
                let (r, _) = ui.allocate_exact_size(Vec2::splat(8.), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.8, color);
            });
        });
        ui.add_space(7.);
    }

    fn update_controls(&mut self, ui: &mut Ui) {
        let busy =
            self.jobs > 0 || self.draft.is_some() || self.status.lock().unwrap().0.contains('%');
        if self
            .updater
            .ui(ui, self.settings, busy, self.preferences.auto_update)
        {
            self.desktop.quit(ui.ctx());
        }
    }

    fn transfer(&mut self, ui: &mut Ui, p: Palette) {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 144.), Sense::hover());
        let drag = ui.input(|i| !i.raw.hovered_files.is_empty());
        let bg = &self.graphics.banners[ui.visuals().dark_mode as usize];
        Image::new((bg.id(), area.size()))
            .corner_radius(20)
            .paint_at(ui, area);
        let w = (area.width() - 396.).clamp(120., 270.);
        let artwork = Rect::from_center_size(
            area.right_center() - vec2(w * 0.55, 0.),
            vec2(w, w * 160. / 300.),
        );
        Image::new(&self.graphics.art).paint_at(ui, artwork);
        if drag {
            ui.painter()
                .rect_stroke(area, 20, (2., p.accent), StrokeKind::Inside);
        }
        let mut left = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(22., 18.))));
        left.spacing_mut().item_spacing.y = 5.;
        left.label(
            RichText::new(if drag {
                "Отпустите файлы"
            } else {
                "Общий буфер"
            })
            .font(bold(26.)),
        );
        let tip = self
            .computers
            .as_ref()
            .filter(|mac| mac.book.devices.len() > 1)
            .map_or_else(
                || "Вставьте из буфера или перетащите файлы сюда".to_owned(),
                |mac| {
                    format!(
                        "Новые записи попадут в «{}»",
                        mac.book.devices[mac.book.active].name
                    )
                },
            );
        left.scope(|ui| {
            ui.set_width(area.width() - w - 36.);
            ui.add(Label::new(RichText::new(&tip).size(14.).color(p.secondary)).truncate())
                .on_hover_text(tip);
        });
        left.add_space(9.);
        left.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 36.;
            let paste = if cfg!(target_os = "macos") {
                "Вставить  ⌘V"
            } else {
                "Вставить  Ctrl+V"
            };
            if ui
                .add(primary(self.graphics.button(
                    Icon::Paste,
                    paste,
                    Color32::WHITE,
                )))
                .clicked()
            {
                if let Err(e) = self.paste() {
                    self.notify(e);
                }
            }
            if ui
                .add(self.graphics.button(Icon::Folder, "Файлы", p.text))
                .on_hover_text("Выбрать файлы")
                .clicked()
            {
                if let Some(paths) = rfd::FileDialog::new().pick_files() {
                    self.files(paths);
                }
            }
            if ui
                .add(self.graphics.button(Icon::Write, "Текст", p.text))
                .on_hover_text("Написать текст или ссылку")
                .clicked()
            {
                self.draft = Some(String::new());
            }
        });
        ui.add_space(9.);
    }

    fn history(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            ui.heading("История");
            ui.label(
                RichText::new(self.rows.len().to_string())
                    .size(15.)
                    .color(p.secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let search = ui.add(
                    TextEdit::singleline(&mut self.search)
                        .hint_text(RichText::new("Поиск по истории").color(p.secondary))
                        .margin(Margin {
                            left: 33,
                            right: 10,
                            top: 7,
                            bottom: 7,
                        })
                        .desired_width(190.),
                );
                let rect = Rect::from_center_size(
                    search.rect.left_center() - vec2(16., 0.),
                    Vec2::splat(17.),
                );
                self.graphics
                    .icon(Icon::Search, p.secondary, 17.)
                    .paint_at(ui, rect);
                if self.preview.is_none()
                    && self.draft.is_none()
                    && self.remove.is_none()
                    && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
                {
                    search.request_focus();
                }
                if !self.search.is_empty()
                    && self
                        .graphics
                        .tool(ui, Icon::Close, "Очистить поиск", p.secondary)
                        .clicked()
                {
                    self.search.clear();
                }
            });
        });
        segments(
            ui,
            p,
            &mut self.filter,
            &[
                (Kind::All, "Все"),
                (Kind::Image, "Изображения"),
                (Kind::Link, "Ссылки"),
                (Kind::Text, "Текст"),
                (Kind::File, "Файлы"),
            ],
        );
        ui.add_space(3.);
        let query = self.search.trim().to_lowercase();
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let title = item.text.as_ref().unwrap_or(&item.name);
                ((self.filter == Kind::All || item.kind() == self.filter)
                    && (query.is_empty() || title.to_lowercase().contains(&query)))
                .then_some(index)
            })
            .collect();
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !rows.iter().any(|&i| self.rows[i].id == *id))
        {
            self.selected = None;
            self.preview = None;
        }
        if rows.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.32 - 40.).max(5.));
                let empty = self.rows.is_empty();
                ui.add(self.graphics.icon(
                    if empty { Icon::History } else { Icon::Search },
                    p.secondary,
                    32.,
                ));
                ui.label(
                    RichText::new(if empty {
                        "Здесь появятся ваши записи"
                    } else {
                        "Ничего не найдено"
                    })
                    .font(bold(17.)),
                );
                if empty {
                    ui.colored_label(p.secondary, "Можно добавлять файлы и текст даже без связи.");
                } else if ui.button("Сбросить фильтры").clicked() {
                    self.search.clear();
                    self.filter = Kind::All;
                }
            });
            return;
        }
        let height = if self.preferences.compact { 54. } else { 72. };
        ui.spacing_mut().item_spacing.y = 7.;
        let mut area = ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false]);
        let mut hovered = None;
        let mut clicked = None;
        let keys = self.preview_keys(ui.ctx(), &rows);
        if let Some(index) = keys.scroll {
            let offset = (index as f32 + 0.5) * (height + 7.) - ui.available_height() / 2.;
            area = area.vertical_scroll_offset(offset.max(0.));
        }
        area.show_rows(ui, height, rows.len(), |ui, range| {
            for &index in &rows[range] {
                let item = self.rows[index].clone();
                let r = ui
                    .push_id(&item.id, |ui| self.row(ui, p, &item, height))
                    .inner;
                if r.hovered() {
                    hovered = Some(index);
                }
                if r.clicked() {
                    clicked = Some(index);
                }
            }
        });
        if let Some(index) = clicked.or_else(|| keys.open.then(|| hovered.unwrap_or(rows[0]))) {
            self.open_preview(ui.ctx(), index);
        }
        self.quick_look(ui.ctx(), p);
    }

    fn row(&mut self, ui: &mut Ui, p: Palette, item: &Item, height: f32) -> Response {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(rect, 14, p.surface);
        ui.painter()
            .rect_stroke(rect, 14, (1., p.line), StrokeKind::Inside);
        let kind = item.kind();
        let side = if self.preferences.compact { 36. } else { 48. };
        let tile = Rect::from_center_size(
            rect.left_center() + vec2(12. + side / 2., 0.),
            Vec2::splat(side),
        );
        let (icon, light, night, label) = match kind {
            Kind::Image => (Icon::Image, 0x8252db, 0xc5a3ff, "Изображение"),
            Kind::Text => (Icon::Text, 0x2461c3, 0x87bcff, "Текст"),
            Kind::Link => (Icon::Link, 0x00827d, 0x5bdbbf, "Ссылка"),
            _ => (Icon::File, 0xad6203, 0xffb04d, "Файл"),
        };
        let ink = rgb(if ui.visuals().dark_mode { night } else { light });
        ui.painter().rect_filled(tile, 10, ink.gamma_multiply(0.12));
        let preview = if self.preferences.previews && kind == Kind::Image {
            self.previews.get(ui.ctx(), &self.store, &item.id)
        } else {
            None
        };
        if let Some(image) = preview {
            let aspect = image.aspect_ratio();
            let size = vec2((1. / aspect).min(1.), aspect.min(1.));
            let uv = Rect::from_center_size(pos2(0.5, 0.5), size);
            Image::new(image)
                .uv(uv)
                .corner_radius(10)
                .paint_at(ui, tile);
        } else {
            self.graphics
                .icon(icon, ink, 22.)
                .paint_at(ui, Rect::from_center_size(tile.center(), Vec2::splat(22.)));
        }
        let body = Rect::from_min_max(
            pos2(tile.right() + 13., rect.top()),
            rect.right_bottom() - vec2(12., 0.),
        );
        let mut actions = ui.new_child(
            UiBuilder::new()
                .max_rect(body)
                .layout(Layout::right_to_left(Align::Center)),
        );
        actions.spacing_mut().item_spacing.x = 5.;
        if self
            .graphics
            .tool(&mut actions, Icon::Trash, "Удалить везде…", p.secondary)
            .clicked()
        {
            self.remove = Some(item.id.clone());
        }
        if kind == Kind::Image
            && self
                .graphics
                .tool(&mut actions, Icon::Save, "Сохранить оригинал…", p.secondary)
                .clicked()
        {
            self.save(item);
        }
        if kind == Kind::File {
            if actions
                .add(
                    self.graphics
                        .button(Icon::Save, "Сохранить", p.accent)
                        .fill(p.tint)
                        .stroke(Stroke::NONE),
                )
                .clicked()
            {
                self.save(item);
            }
        } else if actions
            .add_enabled(
                !self.copying,
                self.graphics
                    .button(Icon::Copy, "Копировать", p.accent)
                    .fill(p.tint)
                    .stroke(Stroke::NONE),
            )
            .clicked()
        {
            if let Err(e) = self.copy(item) {
                self.notify(e);
            }
        }
        let mut info = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    body.min,
                    actions.available_rect_before_wrap().max - vec2(9., 0.),
                ))
                .layout(Layout::top_down(Align::Min).with_main_align(Align::Center)),
        );
        let title = item.text.as_ref().unwrap_or(&item.name);
        info.spacing_mut().item_spacing.y = 2.;
        info.add_space(if self.preferences.compact { 7. } else { 15. });
        info.add(
            Label::new(RichText::new(title.replace(['\r', '\n'], " ")).size(16.))
                .selectable(false)
                .truncate(),
        );
        let details = if info.available_width() < 270. {
            format!("{}  ·  {}", size(item.size), age(item.time))
        } else {
            format!("{label}  ·  {}  ·  {}", size(item.size), age(item.time))
        };
        info.add(
            Label::new(RichText::new(details).color(p.secondary).size(13.))
                .selectable(false)
                .truncate(),
        );
        let hit = Rect::from_min_max(rect.min, actions.available_rect_before_wrap().max);
        let r = ui.interact(hit, ui.id().with("preview"), Sense::click());
        if r.hovered() || r.has_focus() || self.selected.as_ref() == Some(&item.id) {
            ui.painter()
                .rect_stroke(rect, 14, (1.5, p.accent), StrokeKind::Inside);
        }
        r.on_hover_text("Предпросмотр · Пробел")
            .on_hover_cursor(CursorIcon::PointingHand)
    }

    fn dialog(&mut self, ctx: &Context, p: Palette) {
        let mut close = false;
        let mut note = None;
        let mut submit = false;
        let dialog = Modal::new(Id::new("dialog")).frame(p.panel().inner_margin(22));
        let response = dialog.show(ctx, |ui| {
            ui.set_width(410.);
            if let Some(draft) = &mut self.draft {
                ui.heading("Текст или ссылка");
                let edit = ScrollArea::vertical().max_height(190.).show(ui,|ui| {
                    ui.add(TextEdit::multiline(draft).hint_text("Введите текст").desired_rows(5)
                        .margin(10).desired_width(f32::INFINITY))
                }).inner;
                if ui.memory(|m| m.focused().is_none()) && draft.is_empty() {edit.request_focus();}
                ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
                    let button = primary(Button::new(RichText::new("Добавить").color(Color32::WHITE)));
                    if ui.add_enabled(!draft.is_empty(),button).clicked() {
                        submit=true;
                    }
                    close |= ui.button("Отмена").clicked();
                });
            } else if let Some(id) = &self.remove {
                ui.heading("Удалить на обоих устройствах?");
                ui.label("Запись исчезнет из этой истории при синхронизации. Сохранённые вручную файлы останутся.");
                ui.with_layout(Layout::right_to_left(Align::Center),|ui| {
                    if ui.button(RichText::new("Удалить везде").color(p.danger)).clicked() {
                        if let Err(e) = self.store.delete(id) { note = Some(e.to_string()); }
                        close = true;
                    }
                    close |= ui.button("Отмена").clicked();
                });
            }
        });
        if submit {
            if let Some(text) = &self.draft {
                match self.add_text(text) {
                    Ok(()) => {
                        close = true;
                        note = Some("Текст добавлен".into());
                    }
                    Err(e) => note = Some(e.to_string()),
                }
            }
        }
        if let Some(message) = note {
            self.notify(message);
        }
        if close || response.should_close() {
            self.draft = None;
            self.remove = None;
        }
    }

    fn feedback(&self, ctx: &Context, p: Palette) {
        let msg = if self.copying {
            "Копирую изображение…"
        } else if self.jobs > 0 {
            "Копирую файлы…"
        } else if let Some((msg, at)) = &self.note {
            if at.elapsed() > Duration::from_secs(4) {
                return;
            }
            msg
        } else {
            return;
        };
        Area::new(Id::new("feedback"))
            .anchor(Align2::CENTER_BOTTOM, [0., -14.])
            .order(Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(15, 9))
                    .fill(p.text)
                    .corner_radius(18)
                    .show(ui, |ui| {
                        ui.set_max_width(ctx.screen_rect().width() - 80.);
                        ui.label(RichText::new(msg).size(14.).color(p.bg));
                    });
            });
    }
}

fn age(time: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let secs = now.saturating_sub(time) / 1000;
    match secs {
        0..60 => "только что".into(),
        60..3600 => format!("{} мин назад", secs / 60),
        3600..86400 => format!("{} ч назад", secs / 3600),
        _ => format!("{} дн. назад", secs / 86400),
    }
}
