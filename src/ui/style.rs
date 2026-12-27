use crate::{preferences::Theme, store::Result};
use eframe::egui::*;
use std::fs;

pub(super) fn rgb(n: u32) -> Color32 {
    let [_, r, g, b] = n.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub line: Color32,
    pub tint: Color32,
    pub accent: Color32,
    pub danger: Color32,
    pub green: Color32,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let pick = |light, night| rgb(if dark { night } else { light });
        Self {
            bg: pick(0xf4f5fa, 0x12131a),
            surface: pick(0xffffff, 0x20222c),
            text: pick(0x181a29, 0xf5f6ff),
            secondary: pick(0x62687e, 0xaeb4c9),
            line: pick(0xe1e4ed, 0x343744),
            tint: pick(0xeeedff, 0x333153),
            accent: pick(0x5140ce, 0xafa5ff),
            danger: pick(0xc73345, 0xff8090),
            green: pick(0x0d8358, 0x50dfac),
        }
    }
    pub fn panel(self) -> Frame {
        Frame::new()
            .fill(self.surface)
            .stroke((1., self.line))
            .corner_radius(16)
            .inner_margin(16)
    }
}

pub(super) fn set_theme(ctx: &Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => ThemePreference::System,
        Theme::Light => ThemePreference::Light,
        Theme::Dark => ThemePreference::Dark,
    });
}

pub(super) fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}

fn fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut regular = fonts.families[&FontFamily::Proportional].clone();
    let mut heading = regular.clone();
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("Fonts");
    for (name, family, file, face) in [
        ("system", &mut regular, "segoeui.ttf", 0),
        ("semibold", &mut heading, "seguisb.ttf", 1),
    ] {
        let (path, index) = if cfg!(windows) {
            (dir.join(file), 0)
        } else {
            ("/System/Library/Fonts/HelveticaNeue.ttc".into(), face)
        };
        if let Ok(bytes) = fs::read(path) {
            let mut font = FontData::from_owned(bytes);
            font.index = index;
            fonts.font_data.insert(name.into(), font.into());
            family.insert(0, name.into());
        }
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(bold(16.).family, heading);
    ctx.set_fonts(fonts);
}

pub fn configure(ctx: &Context, theme: Theme) {
    fonts(ctx);
    set_theme(ctx, theme);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Heading, bold(19.));
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(15.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.5));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(13.));
        s.spacing.item_spacing = vec2(8., 10.);
        s.spacing.button_padding = vec2(12., 7.);
        s.spacing.icon_spacing = 7.;
        s.spacing.interact_size.y = 32.;
        let v = &mut s.visuals;
        let p = Palette::new(v.dark_mode);
        v.override_text_color = Some(p.text);
        v.window_fill = p.surface;
        v.panel_fill = p.bg;
        v.extreme_bg_color = p.bg;
        v.window_corner_radius = 18.into();
        v.selection.bg_fill = rgb(0x5647da);
        v.selection.stroke = Stroke::new(1., Color32::WHITE);
        let w = &mut v.widgets;
        for widget in [
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
            &mut w.noninteractive,
        ] {
            widget.corner_radius = 10.into();
            widget.bg_stroke = Stroke::new(1., p.line);
            widget.weak_bg_fill = p.surface;
            widget.fg_stroke.color = p.text;
        }
        w.hovered.weak_bg_fill = p.tint;
        w.hovered.bg_stroke.color = p.accent;
        w.active.weak_bg_fill = p.line;
        w.active.bg_stroke.color = p.accent;
        w.active.expansion = -0.5;
        w.hovered.expansion = 0.5;
    });
}

// Each glyph occupies a square in assets/symbols.svg.
#[derive(Clone, Copy)]
pub(super) enum Icon {
    Paste,
    Folder,
    Write,
    Settings,
    Search,
    Copy,
    Save,
    Trash,
    Text,
    Link,
    Image,
    File,
    Back,
    Close,
    History,
    Check,
}

pub struct Graphics {
    pub mark: TextureHandle,
    pub art: TextureHandle,
    symbols: TextureHandle,
    pub banners: [TextureHandle; 2],
}

impl Graphics {
    pub fn new(ctx: &Context) -> Result<Self> {
        let load = |name: &str, bytes: &[u8]| -> Result<TextureHandle> {
            let image = image::load_from_memory(bytes)?.into_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            Ok(ctx.load_texture(
                name,
                ColorImage::from_rgba_unmultiplied(size, &image),
                Default::default(),
            ))
        };
        let gradient = |a: Color32, b: Color32, c: Color32| {
            let mut img = ColorImage::new([256, 64], a);
            for y in 0..64 {
                for x in 0..256 {
                    let t = x as f32 / 255.;
                    img[(x, y)] = a.lerp_to_gamma(b.lerp_to_gamma(c, y as f32 / 63.), t * t);
                }
            }
            ctx.load_texture("banner", img, TextureOptions::LINEAR)
        };
        Ok(Self {
            mark: load("mark", include_bytes!("../../assets/window.png"))?,
            art: load("transfer", include_bytes!("../../assets/transfer.png"))?,
            symbols: load("symbols", include_bytes!("../../assets/symbols.png"))?,
            banners: [
                gradient(rgb(0xeaeaff), rgb(0xafdcff), rgb(0xbba8ff)),
                gradient(rgb(0x272642), rgb(0x1d4c82), rgb(0x584893)),
            ],
        })
    }

    pub(super) fn icon(&self, icon: Icon, color: Color32, size: f32) -> Image<'static> {
        let i = icon as u8 as f32;
        let uv = Rect::from_min_max(pos2(i / 16., 0.), pos2((i + 1.) / 16., 1.));
        Image::new((self.symbols.id(), Vec2::splat(size)))
            .uv(uv)
            .tint(color)
    }

    pub(super) fn button(&self, icon: Icon, label: &str, color: Color32) -> Button<'static> {
        Button::image_and_text(
            self.icon(icon, color, 18.),
            RichText::new(label).color(color),
        )
        .wrap_mode(TextWrapMode::Extend)
    }

    pub(super) fn tool(&self, ui: &mut Ui, icon: Icon, hint: &str, color: Color32) -> Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), hint));
        if resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(rect, 9, color.gamma_multiply(0.12));
        }
        self.icon(icon, color, 18.)
            .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(18.)));
        resp.on_hover_text(hint)
            .on_hover_cursor(CursorIcon::PointingHand)
    }
}

pub(super) fn primary(button: Button<'_>) -> Button<'_> {
    button.fill(rgb(0x5845e7)).stroke(Stroke::NONE)
}

pub(super) fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    p: Palette,
    value: &mut T,
    choices: &[(T, &str)],
) {
    Frame::new()
        .fill(p.line)
        .corner_radius(11)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding = vec2(12., 4.);
            ui.spacing_mut().interact_size.y = 27.;
            ui.horizontal(|ui| {
                for &(option, name) in choices {
                    let selected = option == *value;
                    let mut b = Button::new(RichText::new(name).size(13.5).color(if selected {
                        p.text
                    } else {
                        p.secondary
                    }))
                    .corner_radius(8)
                    .stroke(Stroke::NONE);
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    if selected {
                        b = b.fill(p.surface);
                    }
                    if ui.add(b).clicked() {
                        *value = option;
                    }
                }
            });
        });
}

pub(super) fn toggle(ui: &mut Ui, p: Palette, label: &str, on: &mut bool) {
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label));
    let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.14);
    let track = Rect::from_center_size(rect.right_center() - vec2(22., 0.), vec2(44., 25.));
    let paint = ui.painter();
    paint.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.),
        p.text,
    );
    paint.rect_filled(track, 13, rgb(0x9399ab).lerp_to_gamma(rgb(0x5845e7), t));
    paint.circle_filled(
        track.left_center() + vec2(12.5 + 19. * t, 0.),
        10.,
        Color32::WHITE,
    );
    if response.has_focus() {
        paint.rect_stroke(track.expand(3.), 16, (1.5, p.accent), StrokeKind::Outside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand);
}
