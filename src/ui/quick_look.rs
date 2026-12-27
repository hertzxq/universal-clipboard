use super::style::*;
use crate::{
    media::Kind,
    preview::{Content, Preview},
    size, App,
};
use eframe::egui::*;

#[derive(Default)]
pub(super) struct Keys {
    pub open: bool,
    pub scroll: Option<usize>,
}

impl App {
    pub(super) fn open_preview(&mut self, ctx: &Context, index: usize) {
        let item = &self.rows[index];
        self.selected = Some(item.id.clone());
        self.preview = Some(Preview::open(ctx, &self.store, item));
    }

    pub(super) fn preview_keys(&mut self, ctx: &Context, rows: &[usize]) -> Keys {
        let mut result = Keys::default();
        if self.draft.is_some()
            || self.remove.is_some()
            || (self.preview.is_none() && ctx.wants_keyboard_input())
        {
            return result;
        }
        let selected = rows
            .iter()
            .position(|&index| Some(&self.rows[index].id) == self.selected.as_ref());
        let pressed = |key: Key| {
            ctx.input(|i|i.events.iter().any(|e|matches!(e,
            Event::Key{key:k,pressed:true,repeat:false,modifiers,..} if *k==key && modifiers.is_none()
        )))
        };
        if pressed(Key::Space) {
            if self.preview.is_none() {
                if let Some(index) = selected {
                    self.open_preview(ctx, rows[index]);
                } else {
                    result.open = true;
                }
            } else {
                self.preview = None;
            }
        } else if pressed(Key::Escape) {
            self.preview = None;
        } else {
            let next = if pressed(Key::ArrowDown) || pressed(Key::ArrowRight) {
                selected.map_or(0, |i| (i + 1).min(rows.len() - 1))
            } else if pressed(Key::ArrowUp) || pressed(Key::ArrowLeft) {
                selected.map_or(rows.len() - 1, |i| i.saturating_sub(1))
            } else {
                return result;
            };
            if Some(next) != selected {
                if self.preview.is_some() {
                    self.open_preview(ctx, rows[next]);
                } else {
                    self.selected = Some(self.rows[rows[next]].id.clone());
                }
                result.scroll = Some(next);
            }
        }
        result
    }

    pub(super) fn quick_look(&mut self, ctx: &Context, p: Palette) {
        let Some(view) = &mut self.preview else {
            return;
        };
        view.poll();
        let kind = view.item.kind();
        let mut close = false;
        let mut save = false;
        let mut copy = false;
        let width = (ctx.screen_rect().width() - 88.).clamp(280., 630.);
        let h = (ctx.screen_rect().height() - 210.).clamp(120., 410.);
        let popup = Modal::new(Id::new("quick-look")).frame(p.panel().inner_margin(18));
        let response = popup.show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                let (name, icon) = match kind {
                    Kind::Text => ("Текст", Icon::Text),
                    Kind::Link => ("Ссылка", Icon::Link),
                    Kind::Image => (view.item.name.as_str(), Icon::Image),
                    _ => (view.item.name.as_str(), Icon::File),
                };
                ui.add(self.graphics.icon(icon, p.accent, 21.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = self
                        .graphics
                        .tool(ui, Icon::Close, "Закрыть · Esc", p.secondary)
                        .clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(RichText::new(name).font(bold(18.))).truncate())
                            .on_hover_text(name);
                    });
                });
            });
            let image = matches!(view.content, Content::Image(..));
            let height = if matches!(view.content, Content::Text(..)) {
                h.min(240.)
            } else if matches!(view.content, Content::Details | Content::Error) {
                h.min(145.)
            } else {
                h
            };
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            ui.painter().rect_filled(rect, 12, p.bg);
            let inner = rect.shrink(12.);
            let mut body = ui.new_child(
                UiBuilder::new()
                    .id_salt((&view.item.id, view.page))
                    .max_rect(inner),
            );
            body.set_clip_rect(inner);
            match &view.content {
                Content::Loading => {
                    body.centered_and_justified(|ui| {
                        ui.spinner();
                    });
                }
                Content::Text(pages, _) => {
                    ScrollArea::vertical().show(&mut body, |ui| {
                        ui.add(
                            Label::new(RichText::new(&pages[view.page]).size(16.))
                                .wrap()
                                .selectable(true),
                        );
                    });
                }
                Content::Image(texture, _) => {
                    let fit = (inner.size() / texture.size_vec2()).min_elem();
                    if view.zoom {
                        ScrollArea::both().show(&mut body, |ui| {
                            ui.add(
                                Image::new(texture)
                                    .fit_to_exact_size(texture.size_vec2() * (fit * 2.).max(1.)),
                            );
                        });
                    } else {
                        let display =
                            Rect::from_center_size(inner.center(), texture.size_vec2() * fit);
                        Image::new(texture)
                            .corner_radius(5)
                            .paint_at(&body, display);
                        if body
                            .interact(display, body.id().with("zoom"), Sense::click())
                            .on_hover_cursor(CursorIcon::ZoomIn)
                            .clicked()
                        {
                            view.zoom = true;
                        }
                    }
                }
                Content::Details | Content::Error => {
                    body.vertical_centered(|ui| {
                        ui.add_space((inner.height() / 2. - 36.).max(0.));
                        ui.add(self.graphics.icon(Icon::File, p.secondary, 36.));
                        ui.colored_label(
                            p.secondary,
                            if matches!(view.content, Content::Error) {
                                "Не удалось загрузить предпросмотр"
                            } else {
                                "Для этого формата нет предпросмотра"
                            },
                        );
                    });
                }
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                if let Content::Text(pages, clipped) = &view.content {
                    if pages.len() > 1 {
                        if ui
                            .add_enabled(view.page > 0, Button::new("Назад"))
                            .clicked()
                        {
                            view.page -= 1;
                        }
                        ui.small(format!("{} / {}", view.page + 1, pages.len()));
                        if ui
                            .add_enabled(view.page + 1 < pages.len(), Button::new("Далее"))
                            .clicked()
                        {
                            view.page += 1;
                        }
                        if *clipped {
                            ui.small("Первые 1 МиБ");
                        }
                    } else {
                        ui.colored_label(p.secondary, size(view.item.size));
                    }
                } else if image {
                    if ui
                        .button(if view.zoom {
                            "Вписать"
                        } else {
                            "Увеличить"
                        })
                        .clicked()
                    {
                        view.zoom = !view.zoom;
                    }
                    if let Content::Image(_, dim) = view.content {
                        if kind == Kind::Image {
                            ui.small(format!("{} × {}", dim[0], dim[1]));
                        } else if view.item.name.to_ascii_lowercase().ends_with(".pdf") {
                            ui.small("Первая страница");
                        }
                    }
                } else {
                    ui.colored_label(p.secondary, size(view.item.size));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if kind != Kind::File {
                        copy = ui
                            .add_enabled(
                                !self.copying,
                                primary(self.graphics.button(
                                    Icon::Copy,
                                    "Копировать",
                                    Color32::WHITE,
                                )),
                            )
                            .clicked();
                    }
                    if view.item.text.is_none() {
                        if kind == Kind::Image {
                            save = self
                                .graphics
                                .tool(ui, Icon::Save, "Сохранить оригинал…", p.secondary)
                                .clicked();
                        } else {
                            save = ui
                                .add(self.graphics.button(Icon::Save, "Сохранить", p.accent))
                                .clicked();
                        }
                    }
                });
            });
        });
        let item = view.item.clone();
        if close || response.should_close() {
            self.preview = None;
        }
        if copy {
            if let Err(e) = self.copy(&item) {
                self.notify(e);
            }
        }
        if save {
            self.save(&item);
        }
    }
}
