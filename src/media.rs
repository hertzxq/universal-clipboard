use crate::store::{Item, Result, Store};
use eframe::egui::{ColorImage, Context, TextureHandle};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::{collections::VecDeque, path::Path, sync::mpsc, thread};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    All,
    Text,
    Link,
    Image,
    File,
}

impl Item {
    pub fn kind(&self) -> Kind {
        if let Some(text) = &self.text {
            let s = text.trim();
            if ["http://", "https://"].iter().any(|prefix| {
                s.get(..prefix.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
                    && s.len() > prefix.len()
                    && !s.contains(char::is_whitespace)
            }) {
                return Kind::Link;
            }
            return Kind::Text;
        }
        let ext = Path::new(&self.name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        match ext.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => Kind::Image,
            _ => Kind::File,
        }
    }
}

pub fn store_image(store: &Store, pic: arboard::ImageData<'_>) -> Result<()> {
    use image::ImageEncoder;
    use std::io::Write;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &pic.bytes,
        pic.width.try_into()?,
        pic.height.try_into()?,
        image::ExtendedColorType::Rgba8,
    )?;
    store.add("Снимок.png".into(), None, png.len() as u64, |f| {
        Ok(f.write_all(&png)?)
    })
}

// The store uses extensionless files named "data". Decode from the actual header.
pub fn decode(path: &Path) -> Result<DynamicImage> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 {
        return Err("Слишком большое изображение".into());
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

pub fn clipboard_image(path: &Path) -> Result<arboard::ImageData<'static>> {
    let rgba = decode(path)
        .map_err(|_| "Не удалось прочитать изображение. Попробуйте сохранить оригинал.")?
        .into_rgba8();
    Ok(arboard::ImageData {
        width: rgba.width() as usize,
        height: rgba.height() as usize,
        bytes: rgba.into_raw().into(),
    })
}

pub fn copy_image(path: &Path) -> Result<()> {
    let data = clipboard_image(path)?;
    arboard::Clipboard::new()?.set_image(data)?;
    Ok(())
}

// Only visible rows request previews. Allow one decode at a time and cache failures too.
#[derive(Default)]
pub struct Previews {
    pending: Option<(String, mpsc::Receiver<Option<ColorImage>>)>,
    cache: VecDeque<(String, Option<TextureHandle>)>,
}

impl Previews {
    pub fn get(&mut self, ctx: &Context, store: &Store, id: &str) -> Option<&TextureHandle> {
        if let Some((key, rx)) = self.pending.take() {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.pending = Some((key, rx)),
                result => {
                    let texture = result
                        .ok()
                        .flatten()
                        .map(|img| ctx.load_texture(&key, img, Default::default()));
                    self.cache.push_front((key, texture));
                    self.cache.truncate(96);
                }
            }
        }
        if let Some((_, texture)) = self.cache.iter().find(|(key, _)| key == id) {
            return texture.as_ref();
        }
        if self.pending.is_none() {
            let (tx, rx) = mpsc::channel();
            self.pending = Some((id.into(), rx));
            let path = store.data(id);
            let ctx = ctx.clone();
            thread::spawn(move || {
                let preview = decode(&path).ok().map(|img| {
                    let thumb = img.thumbnail(144, 144).into_rgba8();
                    ColorImage::from_rgba_unmultiplied(
                        [thumb.width() as usize, thumb.height() as usize],
                        &thumb,
                    )
                });
                let _ = tx.send(preview);
                ctx.request_repaint();
            });
        }
        None
    }
}
