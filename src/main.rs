#![cfg_attr(windows, windows_subsystem = "windows")]
mod link;
mod store;
#[cfg(test)]
mod tests;
mod update;
use eframe::egui::{self, Color32, RichText};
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

struct App {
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
    note: String,
    remove: Option<String>,
    draft: Option<String>,
    work: mpsc::Sender<String>,
    events: mpsc::Receiver<String>,
}
impl App {
    fn new() -> Result<Self> {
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
        Ok(Self {
            updater: Default::default(),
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
            note: String::new(),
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
        self.note.clear();
        Ok(())
    }
    fn task(&mut self, f: impl FnOnce(&Store) -> Result<()> + Send + 'static) {
        let store = self.store.clone();
        self.jobs += 1;
        let tx = self.work.clone();
        self.note = "Копирую на диск…".into();
        thread::spawn(move || {
            let result = f(&store)
                .map(|_| "Готово".to_string())
                .unwrap_or_else(|e| e.to_string());
            let _ = tx.send(result);
        });
    }
    fn files(&mut self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.task(move |s| {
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
            let (w, h) = (pic.width as u32, pic.height as u32);
            let bytes = pic.bytes.into_owned();
            self.task(move |s| {
                use image::ImageEncoder;
                let mut data = Vec::new();
                image::codecs::png::PngEncoder::new(&mut data).write_image(
                    &bytes,
                    w,
                    h,
                    image::ExtendedColorType::Rgba8,
                )?;
                s.add("Снимок.png".into(), None, data.len() as u64, |f| {
                    use std::io::Write;
                    Ok(f.write_all(&data)?)
                })
            });
            return Ok(());
        }
        let text = clip
            .get_text()
            .map_err(|_| "Скопируйте текст, файл или изображение")?;
        if self.pair.as_ref().is_some_and(|p| p.code == text.trim()) {
            return Err("Код подключения нельзя добавить в историю".into());
        }
        self.store.add_text(&text)?;
        self.note = "Текст сохранён".into();
        Ok(())
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Связь устройств");
        if let Some(p) = &self.pair {
            if let Some(ip) = p.host {
                ui.label(format!("Адрес ПК   {ip}"));
            } else {
                ui.label("Введите эти данные в приложении на Mac. Храните код в секрете.");
                ui.monospace(format!(
                    "IP   {}",
                    link::local_ip()
                        .map(|x| x.to_string())
                        .unwrap_or("см. ipconfig".into())
                ));
                ui.horizontal(|ui| {
                    ui.monospace(&p.code);
                    if ui.button("Копировать код").clicked() {
                        ui.ctx().copy_text(p.code.clone());
                    }
                });
            }
            if self.confirm_reset {
                ui.label("Сбросить привязку и закрыть приложение? История останется.");
                ui.horizontal(|ui| {
                    if ui.button("Сбросить и выйти").clicked() {
                        match fs::remove_file(self.store.0.join("pair.json")) {
                            Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => self.note = e.to_string(),
                        }
                    }
                    if ui.button("Отмена").clicked() {
                        self.confirm_reset = false;
                    }
                });
            } else if ui.button("Сбросить привязку…").clicked() {
                self.confirm_reset = true;
            }
        } else {
            ui.label("Откройте «Устройства» на ПК и введите адрес и код.");
            ui.add(egui::TextEdit::singleline(&mut self.address).hint_text("IPv4 компьютера"));
            ui.add(
                egui::TextEdit::singleline(&mut self.secret)
                    .desired_width(500.)
                    .hint_text("Код подключения")
                    .password(true),
            );
            if ui.button("Связать и запомнить").clicked() {
                if let Err(e) = self.pair() {
                    self.note = e.to_string()
                }
            }
        }
    }
    fn action(&mut self, item: &Item) -> Result<()> {
        let path = self.store.data(&item.id);
        if item.text.is_some() {
            let text = fs::read_to_string(path)?;
            arboard::Clipboard::new()?.set_text(text)?;
            self.note = "Текст скопирован".into();
        } else if let Some(dest) = rfd::FileDialog::new().set_file_name(&item.name).save_file() {
            self.task(move |_| {
                fs::copy(path, dest)?;
                Ok(())
            })
        }
        Ok(())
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
const ACCENT: Color32 = Color32::from_rgb(83, 68, 218);
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(500));
        while let Ok(note) = self.events.try_recv() {
            self.jobs = self.jobs.saturating_sub(1);
            self.note = note;
        }
        if self.store.needs_refresh() {
            match self.store.list() {
                Ok(rows) => self.rows = rows,
                Err(e) => self.note = e.to_string(),
            }
        }
        if !ctx.wants_keyboard_input()
            && self.draft.is_none()
            && (!self.settings || self.pair.is_some())
        {
            if ctx.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
                    || i.modifiers.command && i.key_pressed(egui::Key::V)
            }) {
                if let Err(e) = self.paste() {
                    self.note = e.to_string()
                }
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
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .inner_margin(22)
                    .fill(Color32::from_rgb(245, 246, 252)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10., 10.);
                ui.spacing_mut().button_padding = egui::vec2(12., 8.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Перекинь").size(27.).strong().color(ACCENT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if self.settings {
                                "Свернуть"
                            } else {
                                "Устройства"
                            })
                            .clicked()
                        {
                            self.settings = !self.settings;
                            self.confirm_reset = false
                        }
                        let (msg, when) = self.status.lock().unwrap().clone();
                        if when.elapsed() > Duration::from_secs(12) {
                            ui.label("Офлайн · история на диске");
                        } else {
                            ui.colored_label(
                                if msg == "Синхронизировано" {
                                    Color32::from_rgb(13, 122, 85)
                                } else {
                                    Color32::DARK_GRAY
                                },
                                msg,
                            );
                        }
                    });
                });
                let transferring = self.status.lock().unwrap().0.contains('%');
                self.updater.ui(
                    ui,
                    self.settings,
                    self.jobs > 0 || self.draft.is_some() || transferring,
                );
                if self.settings {
                    egui::Frame::new()
                        .fill(Color32::WHITE)
                        .inner_margin(14)
                        .corner_radius(12)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            self.settings(ui);
                        });
                }
                egui::Frame::new()
                    .fill(Color32::from_rgb(232, 230, 255))
                    .inner_margin(18)
                    .corner_radius(14)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.heading("Общий буфер");
                        ui.label(
                            "Перетащите файлы сюда или добавьте текст, ссылку и снимки экрана.",
                        );
                        ui.horizontal_wrapped(|ui| {
                            let caption = if cfg!(target_os = "macos") {
                                "Вставить  ·  Cmd+V"
                            } else {
                                "Вставить  ·  Ctrl+V"
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(caption).color(Color32::WHITE))
                                        .fill(ACCENT),
                                )
                                .clicked()
                            {
                                if let Err(e) = self.paste() {
                                    self.note = e.to_string()
                                }
                            }
                            if ui.button("Выбрать файлы").clicked() {
                                if let Some(paths) = rfd::FileDialog::new().pick_files() {
                                    self.files(paths)
                                }
                            }
                            if ui.button("Написать текст").clicked() {
                                self.draft = Some(String::new())
                            }
                        });
                        if let Some(draft) = &mut self.draft {
                            ui.add(
                                egui::TextEdit::multiline(draft)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY),
                            );
                            ui.horizontal(|ui| {
                                if ui.button("Добавить").clicked() {
                                    match self.store.add_text(self.draft.as_ref().unwrap()) {
                                        Ok(()) => {
                                            self.draft = None;
                                            self.note = "Сохранено".into()
                                        }
                                        Err(e) => self.note = e.to_string(),
                                    }
                                }
                                if ui.button("Отмена").clicked() {
                                    self.draft = None;
                                }
                            });
                        }
                    });
                if !self.note.is_empty() {
                    ui.label(&self.note);
                }
                ui.horizontal(|ui| {
                    ui.heading(format!("История  ·  {}", self.rows.len()));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search).hint_text("Поиск по истории"),
                    );
                });
                let query = self.search.trim().to_lowercase();
                let mut action = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.rows.is_empty() {
                        ui.label("Пока пусто. Записи можно добавлять даже без связи.");
                    }
                    for item in &self.rows {
                        let title = item.text.as_ref().unwrap_or(&item.name);
                        if !title.to_lowercase().contains(&query) {
                            continue;
                        }
                        egui::Frame::new()
                            .fill(Color32::WHITE)
                            .corner_radius(10)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width((ui.available_width() - 250.).max(95.));
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(title.replace(['\r', '\n'], " "))
                                                    .strong(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(title);
                                        ui.small(size(item.size));
                                    });
                                    if self.remove.as_ref() == Some(&item.id) {
                                        if ui.button("Удалить везде").clicked() {
                                            if let Err(e) = self.store.delete(&item.id) {
                                                self.note = e.to_string()
                                            }
                                            self.remove = None;
                                        }
                                        if ui.button("Нет").clicked() {
                                            self.remove = None;
                                        }
                                    } else {
                                        if ui
                                            .button(if item.text.is_some() {
                                                "Копировать"
                                            } else {
                                                "Сохранить"
                                            })
                                            .clicked()
                                        {
                                            action = Some(item.clone())
                                        }
                                        if ui.button("Удалить").clicked() {
                                            self.remove = Some(item.id.clone());
                                        }
                                    }
                                });
                            });
                    }
                });
                if let Some(item) = action {
                    if let Err(e) = self.action(&item) {
                        self.note = e.to_string()
                    }
                }
            });
    }
}
fn run() -> Result<()> {
    let app = App::new()?;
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
            .with_inner_size([770., 700.])
            .with_min_inner_size([590., 480.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Перекинь",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            cc.egui_ctx.style_mut(|s| {
                s.text_styles
                    .insert(egui::TextStyle::Body, egui::FontId::proportional(16.));
                s.text_styles
                    .insert(egui::TextStyle::Button, egui::FontId::proportional(15.));
            });
            Ok(Box::new(app))
        }),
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
