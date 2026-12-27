use super::*;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
struct Nodes(Store, Store, PathBuf);
impl Nodes {
    fn new() -> Self {
        let root = env::temp_dir().join(format!("perekin-{}", link::new_code()));
        Self(
            Store::open(root.join("pc")).unwrap(),
            Store::open(root.join("mac")).unwrap(),
            root,
        )
    }
    fn exchange(&self, a: [u8; 32], b: [u8; 32]) -> (bool, bool) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let pc = self.0.clone();
        let status = || Arc::new(Mutex::new((String::new(), Instant::now())));
        let server = thread::spawn(move || {
            link::sync(listener.accept().unwrap().0, &a, false, &pc, &status()).is_ok()
        });
        let client = link::sync(
            TcpStream::connect(addr).unwrap(),
            &b,
            true,
            &self.1,
            &status(),
        )
        .is_ok();
        (server.join().unwrap(), client)
    }
}
impl Drop for Nodes {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.2);
    }
}
#[test]
fn sleep_restart_catch_up_both_directions() -> Result<()> {
    let pair = Nodes::new();
    let pc = load(&pair.0, false)?.unwrap();
    let mac = Pair {
        code: pc.code.clone(),
        host: Some(Ipv4Addr::LOCALHOST),
    };
    persist(&pair.1, &mac)?;
    let k = link::key(&pc.code)?;
    assert_eq!(pair.exchange(k, k), (true, true));
    pair.0.add_text("Сообщение с ПК")?;
    let name = "Видео.mp4";
    let path = pair.2.join(name);
    let data = vec![42u8; 8 * 1024 * 1024 + 15];
    fs::write(&path, &data)?;
    pair.1.import(&path)?;
    fs::remove_file(path)?;
    let pc = load(&pair.0, false)?.unwrap();
    let mac = load(&pair.1, true)?.unwrap();
    assert_eq!(
        pair.exchange(link::key(&pc.code)?, link::key(&mac.code)?),
        (true, true)
    );
    assert_eq!(pair.exchange(k, k), (true, true));
    for s in [&pair.0, &pair.1] {
        let items = s.list()?;
        assert_eq!(items.len(), 2);
        for item in items {
            let bytes = fs::read(s.data(&item.id))?;
            if item.name == name {
                assert_eq!(bytes, data)
            } else {
                assert_eq!(bytes, "Сообщение с ПК".as_bytes())
            }
        }
    }
    let id = pair.0.list()?[0].id.clone();
    pair.0.delete(&id)?;
    assert_eq!(pair.exchange(k, k), (true, true));
    assert!(pair.1.removed(&id));
    assert!(!pair.1.data(&id).exists());
    assert_eq!(pair.0.list()?.len(), 1);
    Ok(())
}
#[test]
fn wrong_code_does_not_sync() -> Result<()> {
    let pair = Nodes::new();
    pair.0.add_text("local")?;
    assert_eq!(pair.exchange(random(), random()), (false, false));
    assert!(pair.1.list()?.is_empty());
    Ok(())
}
#[test]
fn interrupted_file_is_not_published() -> Result<()> {
    let pair = Nodes::new();
    assert!(pair.0.add("x".into(), None, 999, |_| Ok(())).is_err());
    assert!(pair.0.list()?.is_empty());
    assert!(!valid("../bad"));
    Ok(())
}

fn sample_image() -> arboard::ImageData<'static> {
    arboard::ImageData {
        width: 2,
        height: 2,
        bytes: vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 32, 64, 96, 128,
        ]
        .into(),
    }
}

#[test]
fn pasted_screenshot_preserves_pixels_after_sync() -> Result<()> {
    let pair = Nodes::new();
    let key = random();
    media::store_image(&pair.1, sample_image())?;
    assert_eq!(pair.exchange(key, key), (true, true));
    for node in [&pair.0, &pair.1] {
        let item = node.list()?.pop().unwrap();
        assert!(item.kind() == media::Kind::Image);
        let path = node.data(&item.id);
        let image = media::clipboard_image(&path)?;
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.bytes, sample_image().bytes);
        assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 2);
    }
    Ok(())
}

#[test]
fn imported_images_and_invalid_data() -> Result<()> {
    let pair = Nodes::new();
    let img = image::RgbImage::from_pixel(3, 2, image::Rgb([10, 20, 30]));
    for ext in ["JPG", "png", "webp", "bmp", "gif"] {
        let src = pair.2.join(format!("Фото.{ext}"));
        img.save(&src)?;
        pair.0.import(&src)?;
        fs::remove_file(&src)?;
    }
    let rows = pair.0.list()?;
    assert_eq!(rows.len(), 5);
    for item in rows {
        assert!(item.kind() == media::Kind::Image);
        let pic = media::clipboard_image(&pair.0.data(&item.id))?;
        assert_eq!((pic.width, pic.height, pic.bytes.len()), (3, 2, 24));
    }
    let broken = pair.2.join("broken.png");
    fs::write(&broken, b"invalid")?;
    assert!(media::clipboard_image(&broken).is_err());
    assert_eq!(fs::read(&broken)?, b"invalid");
    Ok(())
}

#[test]
fn preferences_stay_local_and_survive_reopening() -> Result<()> {
    let pair = Nodes::new();
    let mut prefs = Preferences::load(&pair.0);
    assert!(prefs.previews && prefs.auto_update && !prefs.compact && !prefs.tray);
    fs::write(
        pair.0 .0.join("preferences.json"),
        br#"{"compact":true,"previews":false}"#,
    )?;
    let legacy = Preferences::load(&pair.0);
    assert!(legacy.compact && !legacy.previews && !legacy.tray);
    prefs.tray = true;
    prefs.theme = preferences::Theme::Dark;
    prefs.previews = false;
    prefs.save(&pair.0)?;
    prefs.compact = true;
    prefs.auto_update = false;
    prefs.save(&pair.0)?;
    let reopened = Store::open(pair.0 .0.clone())?;
    assert!(Preferences::load(&reopened) == prefs);
    let key = random();
    assert_eq!(pair.exchange(key, key), (true, true));
    assert!(Preferences::load(&pair.1) == Preferences::default());
    fs::write(reopened.0.join("preferences.json"), b"broken")?;
    assert!(Preferences::load(&reopened) == Preferences::default());
    Ok(())
}

#[test]
fn separate_links_text_and_files() -> Result<()> {
    let pair = Nodes::new();
    pair.0.add_text("  HTTPS://example.com/pic.png  ")?;
    pair.0.add_text("Посмотрите https://example.com")?;
    pair.0.add("test.zip".to_owned(), None, 0, |_| Ok(()))?;
    let rows = pair.0.list()?;
    for kind in [media::Kind::Text, media::Kind::Link, media::Kind::File] {
        assert_eq!(rows.iter().filter(|r| r.kind() == kind).count(), 1);
    }
    Ok(())
}

#[test]
#[ignore = "writes a test image to the system clipboard"]
fn system_clipboard_roundtrip() -> Result<()> {
    let pair = Nodes::new();
    media::store_image(&pair.0, sample_image())?;
    let item = pair.0.list()?.pop().unwrap();
    let path = pair.0.data(&item.id);
    thread::spawn(move || media::copy_image(&path))
        .join()
        .unwrap()?;
    let image = arboard::Clipboard::new()?.get_image()?;
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&image.bytes[..12], &sample_image().bytes[..12]);
    Ok(())
}
