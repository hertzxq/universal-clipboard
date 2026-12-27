#![cfg_attr(windows, windows_subsystem = "windows")]
mod link;
mod media;
mod preferences;
mod preview;
mod store;
#[cfg(test)]
mod tests;
mod ui;
mod update;
use eframe::egui;
use preferences::Preferences;
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    net::Ipv4Addr,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use store::*;

#[derive(Serialize, Deserialize)]
struct Pair {
    code: String,
    host: Option<Ipv4Addr>,
}
fn home() -> PathBuf {
    env::var_os("PEREKIN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if cfg!(windows) {
                PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join("Perekin")
            } else {
                PathBuf::from(env::var_os("HOME").unwrap())
                    .join("Library/Application Support/Perekin")
            }
        })
}
fn persist(store: &Store, pair: &Pair) -> Result<()> {
    let path = store.0.join("pair.json");
    let temp = store.0.join("pair.new");
    fs::write(&temp, serde_json::to_vec(pair)?)?;
    fs::rename(temp, path)?;
    Ok(())
}
fn load(store: &Store, client: bool) -> Result<Option<Pair>> {
    let path = store.0.join("pair.json");
    if path.exists() {
        let p: Pair = serde_json::from_slice(&fs::read(path)?)?;
        link::key(&p.code)?;
        return Ok(Some(p));
    }
    if client {
        return Ok(None);
    }
    let p = Pair {
        code: link::new_code(),
        host: None,
    };
    persist(store, &p)?;
    Ok(Some(p))
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Import,
    Export,
    Copy,
}

struct App {
    preferences: Preferences,
    filter: media::Kind,
    previews: media::Previews,
    selected: Option<String>,
    preview: Option<preview::Preview>,
    graphics: ui::Graphics,
    copying: bool,
    updater: update::Updater,
    jobs: usize,
    _lock: File,
    store: Store,
    pair: Option<Pair>,
    status: link::Status,
    address: String,
    secret: String,
    settings: bool,
    confirm_reset: bool,
    rows: Vec<Item>,
    search: String,
    note: Option<(String, Instant)>,
    remove: Option<String>,
    draft: Option<String>,
    work: mpsc::Sender<(Job, String)>,
    events: mpsc::Receiver<(Job, String)>,
}
impl App {
    fn new(ctx: &egui::Context) -> Result<Self> {
        let store = Store::open(home())?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(store.0.join("running.lock"))?;
        lock.try_lock().map_err(|_| "Перекинь уже запущен")?;
        for entry in fs::read_dir(&store.0)? {
            let path = entry?.path();
            if path.extension().is_some_and(|x| x == "part")
                && path.file_stem().and_then(|x| x.to_str()).is_some_and(valid)
            {
                fs::remove_dir_all(path)?;
            }
        }
        let client = cfg!(target_os = "macos") || env::args().any(|a| a == "--client");
        let fresh = !store.0.join("pair.json").exists();
        let pair = load(&store, client)?;
        let status = Arc::new(Mutex::new(("Ожидание устройства".into(), Instant::now())));
        if let Some(p) = &pair {
            let key = link::key(&p.code)?;
            if let Some(ip) = p.host {
                link::follow(store.clone(), key, ip, status.clone())
            } else {
                link::serve(store.clone(), key, status.clone())?
            }
        }
        let (work, events) = mpsc::channel();
        let rows = store.list()?;
        let settings = fresh;
        let preferences = Preferences::load(&store);
        ui::configure(ctx, preferences.theme);
        Ok(Self {
            updater: Default::default(),
            graphics: ui::Graphics::new(ctx)?,
            preferences,
            previews: Default::default(),
            selected: None,
            preview: None,
            filter: Default::default(),
            copying: false,
            jobs: 0,
            _lock: lock,
            store,
            pair,
            status,
            address: String::new(),
            secret: String::new(),
            settings,
            confirm_reset: false,
            rows,
            search: String::new(),
            note: None,
            remove: None,
            draft: None,
            work,
            events,
        })
    }
    fn pair(&mut self) -> Result<()> {
        let host = self
            .address
            .trim()
            .parse::<Ipv4Addr>()
            .map_err(|_| "Введите IPv4 компьютера")?;
        if !(host.is_private() || host.is_loopback() || host.is_link_local()) {
            return Err("Нужен адрес локальной сети".into());
        }
        let key = link::key(&self.secret).map_err(|_| "Проверьте код подключения")?;
        let p = Pair {
            code: self.secret.trim().into(),
            host: Some(host),
        };
        persist(&self.store, &p)?;
        link::follow(self.store.clone(), key, host, self.status.clone());
        self.pair = Some(p);
        self.secret.clear();
        self.settings = false;
        self.note = None;
        Ok(())
    }
    fn notify(&mut self, text: impl ToString) {
        self.note = Some((text.to_string(), Instant::now()));
    }
    fn task(&mut self, job: Job, f: impl FnOnce(&Store) -> Result<()> + Send + 'static) {
        let store = self.store.clone();
        self.jobs += 1;
        let tx = self.work.clone();
        self.note = None;
        self.copying |= job == Job::Copy;
        thread::spawn(move || {
            let result = f(&store)
                .map(|_| {
                    match job {
                        Job::Import => "Добавлено в историю",
                        Job::Export => "Файл сохранён",
                        Job::Copy => "Изображение скопировано",
                    }
                    .to_string()
                })
                .unwrap_or_else(|e| e.to_string());
            let _ = tx.send((job, result));
        });
    }
    fn files(&mut self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.task(Job::Import, move |s| {
                for p in paths {
                    s.import(&p)?
                }
                Ok(())
            })
        }
    }
    fn paste(&mut self) -> Result<()> {
        let mut clip = arboard::Clipboard::new()?;
        if let Ok(files) = clip.get().file_list() {
            if !files.is_empty() {
                self.files(files);
                return Ok(());
            }
        }
        if let Ok(pic) = clip.get_image() {
            self.task(Job::Import, move |s| media::store_image(s, pic));
            return Ok(());
        }
        let text = clip
            .get_text()
            .map_err(|_| "Скопируйте текст, файл или изображение")?;
        if self.pair.as_ref().is_some_and(|p| p.code == text.trim()) {
            return Err("Код подключения нельзя добавить в историю".into());
        }
        self.store.add_text(&text)?;
        self.notify("Текст добавлен");
        Ok(())
    }
    fn copy(&mut self, item: &Item) -> Result<()> {
        let path = self.store.data(&item.id);
        if item.text.is_some() {
            arboard::Clipboard::new()?.set_text(fs::read_to_string(path)?)?;
            self.notify("Скопировано");
        } else if item.kind() == media::Kind::Image {
            self.task(Job::Copy, move |_| media::copy_image(&path));
        }
        Ok(())
    }

    fn save(&mut self, item: &Item) {
        if let Some(dest) = rfd::FileDialog::new().set_file_name(&item.name).save_file() {
            let path = self.store.data(&item.id);
            self.task(Job::Export, move |_| {
                fs::copy(path, dest)?;
                Ok(())
            })
        }
    }
}
fn size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} Б");
    }
    let mut x = n as f64;
    for unit in ["КиБ", "МиБ", "ГиБ", "ТиБ"] {
        x /= 1024.;
        if x < 1024. {
            return format!("{x:.1} {unit}");
        }
    }
    format!("{n} Б")
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));
        while let Ok((job, note)) = self.events.try_recv() {
            if job == Job::Copy {
                self.copying = false;
            }
            self.jobs = self.jobs.saturating_sub(1);
            self.notify(note);
        }
        if self.store.needs_refresh() {
            match self.store.list() {
                Ok(rows) => self.rows = rows,
                Err(e) => self.notify(e),
            }
        }
        if !self.settings && self.draft.is_none() && self.remove.is_none() && self.preview.is_none()
        {
            if !ctx.wants_keyboard_input()
                && ctx.input(|i| {
                    i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
                        || i.modifiers.command && i.key_pressed(egui::Key::V)
                })
            {
                if let Err(e) = self.paste() {
                    self.notify(e);
                }
            }
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            self.files(dropped);
        }
        self.show(ctx);
    }
}
fn run() -> Result<()> {
    let icon_bytes: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../assets/mac.png")
    } else {
        include_bytes!("../assets/window.png")
    };
    let icon = image::load_from_memory(icon_bytes)?.into_rgba8();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(egui::IconData {
                width: icon.width(),
                height: icon.height(),
                rgba: icon.into_raw(),
            })
            .with_inner_size([800., 710.])
            .with_min_inner_size([590., 480.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Перекинь",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)?))),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
fn main() {
    if env::var_os("PEREKIN_RESTART").is_some() {
        env::remove_var("PEREKIN_RESTART");
        thread::sleep(Duration::from_millis(1300));
    }
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title("Перекинь")
            .set_description(e.to_string())
            .show();
    }
}
