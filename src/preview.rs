use crate::{
    media::{self, Kind},
    store::{Item, Result, Store},
};
use eframe::egui::{ColorImage, Context, TextureHandle};
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{mpsc, Arc, Mutex},
    thread,
};

pub enum Content {
    Loading,
    Image(TextureHandle, [u32; 2]),
    Text(Vec<String>, bool),
    Details,
    Error,
}

pub struct Preview {
    pub item: Item,
    pub content: Content,
    pub page: usize,
    pub zoom: bool,
    inbox: mpsc::Receiver<Content>,
    _alive: Arc<()>,
}

impl Preview {
    pub fn open(ctx: &Context, store: &Store, item: &Item) -> Self {
        // Coalesce fast keyboard navigation. A closed preview can never replace its successor.
        static DECODER: Mutex<()> = Mutex::new(());
        let alive = Arc::new(());
        let live = Arc::downgrade(&alive);
        let (tx, inbox) = mpsc::channel();
        let path = store.data(&item.id);
        let record = item.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _guard = DECODER.lock().unwrap_or_else(|e| e.into_inner());
            if live.upgrade().is_none() {
                return;
            }
            let content = load(&ctx, &path, &record).unwrap_or(Content::Error);
            if tx.send(content).is_ok() {
                ctx.request_repaint();
            }
        });
        Self {
            item: item.clone(),
            content: Content::Loading,
            page: 0,
            zoom: false,
            inbox,
            _alive: alive,
        }
    }

    pub fn poll(&mut self) {
        if matches!(self.content, Content::Loading) {
            match self.inbox.try_recv() {
                Ok(content) => self.content = content,
                Err(mpsc::TryRecvError::Disconnected) => self.content = Content::Error,
                _ => {}
            }
        }
    }
}

fn load(ctx: &Context, path: &Path, item: &Item) -> Result<Content> {
    let ext = Path::new(&item.name)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if item.text.is_some()
        || matches!(
            ext.as_str(),
            "txt"
                | "md"
                | "csv"
                | "tsv"
                | "json"
                | "toml"
                | "log"
                | "xml"
                | "html"
                | "css"
                | "js"
                | "ts"
                | "py"
                | "rs"
                | "yaml"
                | "yml"
                | "ini"
                | "sql"
                | "svg"
        )
    {
        return text(path);
    }
    let image = if item.kind() == Kind::Image {
        media::decode(path)?
    } else if matches!(
        ext.as_str(),
        "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "pages"
            | "key"
            | "numbers"
            | "rtf"
            | "heic"
            | "tif"
            | "tiff"
            | "mov"
            | "mp4"
            | "m4v"
            | "avi"
            | "mkv"
    ) {
        // Give the system renderer the right suffix without duplicating the user's file.
        let dir = tempfile::tempdir_in(path.parent().ok_or("Нет папки записи")?)?;
        let file = dir.path().join(format!("preview.{ext}"));
        fs::hard_link(path, &file)?;
        let Some(rendered) = native(&file, dir.path())? else {
            return Ok(Content::Details);
        };
        rendered
    } else {
        return Ok(Content::Details);
    };
    let dimensions = [image.width(), image.height()];
    let image = if image.width().max(image.height()) > 2048 {
        image.thumbnail(2048, 2048)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let pixels =
        ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba);
    Ok(Content::Image(
        ctx.load_texture("preview", pixels, Default::default()),
        dimensions,
    ))
}

fn text(path: &Path) -> Result<Content> {
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    let clipped = bytes.len() as u64 > LIMIT;
    if clipped {
        bytes.truncate(LIMIT as usize);
    }
    if bytes.contains(&0) {
        return Ok(Content::Details);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut rest = text.as_ref();
    let mut pages = Vec::new();
    // Bound the amount of text egui needs to shape per frame, even for a 1 MiB paste.
    loop {
        let mut n = rest.len().min(8192);
        while !rest.is_char_boundary(n) {
            n -= 1;
        }
        let (page, next) = rest.split_at(n);
        pages.push(page.to_owned());
        if next.is_empty() {
            break;
        }
        rest = next;
    }
    Ok(Content::Text(pages, clipped))
}

#[cfg(target_os = "macos")]
fn native(file: &Path, dir: &Path) -> Result<Option<image::DynamicImage>> {
    use std::{
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut child = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", "1600", "-o"])
        .arg(dir)
        .arg(file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(25));
    }
    let mut png = file.as_os_str().to_owned();
    png.push(".png");
    let png = Path::new(&png);
    if !png.is_file() {
        return Ok(None);
    }
    Ok(Some(media::decode(png)?))
}

#[cfg(windows)]
fn native(file: &Path, dir: &Path) -> Result<Option<image::DynamicImage>> {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    // SAFETY: This is a dedicated worker thread. Drop all WinRT handles before uninitializing it.
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let result = render_windows(file, dir);
    unsafe {
        RoUninitialize();
    }
    result
}

#[cfg(windows)]
fn render_windows(path: &Path, dir: &Path) -> Result<Option<image::DynamicImage>> {
    use windows::{
        core::HSTRING,
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Storage::{
            FileProperties::{ThumbnailMode, ThumbnailType},
            StorageFile,
            Streams::{DataReader, InMemoryRandomAccessStream},
        },
    };
    let file =
        StorageFile::GetFileFromPathAsync(&HSTRING::from(std::path::absolute(path)?.as_os_str()))?
            .get()?;
    let (input, len) = if path.extension().is_some_and(|e| e == "pdf") {
        let doc = PdfDocument::LoadFromFileAsync(&file)?.get()?;
        let page = doc.GetPage(0)?;
        let size = page.Size()?;
        let scale = 1600. / size.Width.max(size.Height);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((size.Width * scale).round() as u32)?;
        options.SetDestinationHeight((size.Height * scale).round() as u32)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?
            .get()?;
        page.Close()?;
        (stream.GetInputStreamAt(0)?, stream.Size()?)
    } else {
        let thumb = file
            .GetThumbnailAsyncOverloadDefaultOptions(ThumbnailMode::SingleItem, 1200)?
            .get()?;
        if thumb.Type()? != ThumbnailType::Image {
            return Ok(None);
        }
        (thumb.GetInputStreamAt(0)?, thumb.Size()?)
    };
    if len == 0 || len > 32 * 1024 * 1024 {
        return Ok(None);
    }
    let reader = DataReader::CreateDataReader(&input)?;
    let mut bytes = vec![0; reader.LoadAsync(len as u32)?.get()? as usize];
    reader.ReadBytes(&mut bytes)?;
    let out = dir.join("rendered");
    fs::write(&out, bytes)?;
    Ok(Some(media::decode(&out)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_reads_whole_utf8_record_not_just_history_title() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store::open(temp.path().to_owned())?;
        let body = "Полный текст 🖼\n".repeat(10000);
        store.add_text(&body)?;
        let item = store.list()?.pop().unwrap();
        let Content::Text(pages, false) = load(&Context::default(), &store.data(&item.id), &item)?
        else {
            panic!("expected text")
        };
        assert!(pages.len() > 1);
        assert_eq!(pages.concat(), body);
        Ok(())
    }

    #[test]
    fn text_attachment_limit_and_binary_fallback() -> Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        fs::write(file.path(), vec![b'x'; 1024 * 1024 + 1])?;
        assert!(matches!(text(file.path())?, Content::Text(_, true)));
        fs::write(file.path(), b"a\0b")?;
        assert!(matches!(text(file.path())?, Content::Details));
        Ok(())
    }

    #[test]
    fn preview_uses_full_image_dimensions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path().to_owned())?;
        store.import(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/window.png")
                .as_path(),
        )?;
        let item = store.list()?.pop().unwrap();
        assert!(matches!(
            load(&Context::default(), &store.data(&item.id), &item)?,
            Content::Image(_, [256, 256])
        ));
        Ok(())
    }

    #[test]
    fn pdf_first_page_does_not_leave_an_extra_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path().to_owned())?;
        store.import(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/preview.pdf")
                .as_path(),
        )?;
        let item = store.list()?.pop().unwrap();
        let file = store.data(&item.id);
        let Content::Image(_, [w, h]) = load(&Context::default(), &file, &item)? else {
            panic!("missing PDF preview")
        };
        assert!(h > w && w > 100);
        assert_eq!(fs::read_dir(file.parent().unwrap())?.count(), 2);
        Ok(())
    }
}
