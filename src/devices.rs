use crate::{link, store::*, App, Pair};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    folder: String,
    pub pair: Option<Pair>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Book {
    pub devices: Vec<Device>,
    pub active: usize,
    pub auto: bool,
}

impl Book {
    pub fn load(root: &Store) -> Result<Self> {
        let path = root.0.join("pair.json");
        if path.exists() {
            let value: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
            if value.get("devices").is_some() {
                let book: Self = serde_json::from_value(value)?;
                book.validate()?;
                return Ok(book);
            }
        }
        // A pre-0.3.8 Mac keeps its original history, tombstones and code in place.
        let pair = crate::load(root, true)?;
        let book = Self {
            active: 0,
            auto: true,
            devices: vec![Device {
                folder: String::new(),
                name: "Личный ПК".into(),
                pair,
            }],
        };
        book.validate()?;
        Ok(book)
    }

    fn validate(&self) -> Result<()> {
        if self.active >= self.devices.len() {
            return Err("Неизвестная история".into());
        }
        for (i, d) in self.devices.iter().enumerate() {
            let others = &self.devices[..i];
            if (i == 0 && !d.folder.is_empty())
                || (i > 0 && !valid(&d.folder))
                || others.iter().any(|other| other.folder == d.folder)
            {
                return Err("Неверная папка истории".into());
            }
            if d.name.trim().is_empty() || d.name.chars().count() > 32 {
                return Err("Введите название ПК до 32 символов".into());
            }
            if others
                .iter()
                .any(|o| o.name.to_lowercase() == d.name.to_lowercase())
            {
                return Err("Такое название уже занято".into());
            }
            if let Some(pair) = &d.pair {
                let ip = pair.host.ok_or("Нужен адрес ПК")?;
                if !(ip.is_private() || ip.is_loopback() || ip.is_link_local()) {
                    return Err("Нужен адрес локальной сети".into());
                }
                link::key(&pair.code).map_err(|_| "Проверьте код подключения")?;
                if others
                    .iter()
                    .any(|other| other.pair.as_ref().is_some_and(|p| p.code == pair.code))
                {
                    return Err("Этот ПК уже добавлен".into());
                }
            }
        }
        Ok(())
    }

    fn save(&self, root: &Store) -> Result<()> {
        self.validate()?;
        crate::persist(root, self)
    }

    fn history(&self, root: &Store, index: usize) -> Result<Store> {
        if index == 0 {
            return Ok(root.clone());
        }
        let store = Store::open(root.0.join("profiles").join(&self.devices[index].folder))?;
        store.clear_partial_files()?;
        Ok(store)
    }

    pub fn contains_code(&self, text: &str) -> bool {
        self.devices
            .iter()
            .filter_map(|d| d.pair.as_ref())
            .any(|p| p.code == text.trim())
    }
}

pub struct Computers {
    pub book: Book,
    histories: Vec<(Store, link::Status)>,
    client: link::Client,
    pub edit: Option<usize>,
    pub name: String,
    pub forget: Option<usize>,
}

pub fn waiting() -> link::Status {
    Arc::new(Mutex::new(("Ожидание устройства".into(), Instant::now())))
}

impl Computers {
    pub fn load(root: &Store) -> Result<Self> {
        let book = Book::load(root)?;
        let mut histories = Vec::new();
        for i in 0..book.devices.len() {
            histories.push((book.history(root, i)?, waiting()));
        }
        let mut result = Self {
            edit: None,
            name: String::new(),
            forget: None,
            book,
            histories,
            client: link::Client::new(),
        };
        result.connect();
        Ok(result)
    }
    pub fn current(&self) -> (Store, link::Status, Option<Pair>) {
        let i = self.book.active;
        let (store, status) = &self.histories[i];
        (
            store.clone(),
            status.clone(),
            self.book.devices[i].pair.clone(),
        )
    }
    fn connect(&mut self) {
        let mut targets = Vec::new();
        for (i, d) in self.book.devices.iter().enumerate() {
            if i != self.book.active && !self.book.auto {
                continue;
            }
            if let Some(p) = &d.pair {
                let (store, status) = &self.histories[i];
                targets.push(link::Target {
                    slot: i,
                    store: store.clone(),
                    status: status.clone(),
                    key: link::key(&p.code).unwrap(),
                    ip: p.host.unwrap(),
                });
            }
        }
        targets.sort_by_key(|t| t.slot != self.book.active);
        self.client.configure(targets);
    }
}

impl App {
    pub fn apply_book(&mut self, book: Book, reconnect: bool) -> Result<()> {
        let mac = self.computers.as_mut().unwrap();
        book.validate()?;
        let adding = book.devices.len() > mac.histories.len();
        let new_store = if adding {
            Some(book.history(&self.root, mac.histories.len())?)
        } else {
            None
        };
        book.save(&self.root)?;
        if let Some(store) = new_store {
            mac.histories.push((store, waiting()));
        }
        let changed = mac.book.active != book.active;
        mac.book = book;
        if reconnect {
            for (_, s) in &mac.histories {
                *s.lock().unwrap() = ("Ожидание устройства".into(), Instant::now());
            }
            mac.connect();
        }
        (self.store, self.status, self.pair) = mac.current();
        if changed {
            self.rows.clear();
            self.search.clear();
            self.selected = None;
            self.preview = None;
            self.filter = Default::default();
            self.previews = Default::default();
            let name = mac.book.devices[mac.book.active].name.clone();
            self.notify(format!("История · {name}"));
            self.rows = self.store.list()?;
        }
        Ok(())
    }

    pub fn detect_device(&mut self) {
        if self.draft.is_some() || self.remove.is_some() || self.jobs > 0 {
            return;
        }
        let Some(mac) = &self.computers else {
            return;
        };
        let Some(index) = mac.client.detected() else {
            return;
        };
        if index == mac.book.active || !mac.book.auto {
            return;
        }
        let mut next = mac.book.clone();
        next.active = index;
        if let Err(e) = self.apply_book(next, false) {
            self.notify(e);
        }
    }

    pub fn bind_device(&mut self, index: usize) -> Result<()> {
        let mac = self.computers.as_ref().unwrap();
        let mut book = mac.book.clone();
        let host = self
            .address
            .trim()
            .parse::<Ipv4Addr>()
            .map_err(|_| "Введите IPv4 компьютера")?;
        let name = mac.name.trim().to_owned();
        let code = if let Some(pair) = book.devices.get(index).and_then(|d| d.pair.as_ref()) {
            pair.code.clone()
        } else {
            self.secret.trim().into()
        };
        let pair = Some(Pair {
            code,
            host: Some(host),
        });
        if index == book.devices.len() {
            book.devices.push(Device {
                name,
                folder: format!("{:032x}", u128::from_le_bytes(random())),
                pair,
            });
        } else {
            book.devices[index].name = name;
            book.devices[index].pair = pair;
        }
        book.active = index;
        self.apply_book(book, true)?;
        self.close_editor();
        self.settings = false;
        Ok(())
    }

    pub fn close_editor(&mut self) {
        self.secret.clear();
        self.address.clear();
        if let Some(mac) = &mut self.computers {
            mac.edit = None;
            mac.forget = None;
            mac.name.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> Pair {
        Pair {
            host: Some(Ipv4Addr::LOCALHOST),
            code: link::new_code(),
        }
    }
    #[test]
    fn migrate_old_pair_reopen_and_preserve_both_histories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Store::open(dir.path().join("mac"))?;
        let original = pair();
        crate::persist(&root, &original)?;
        root.add_text("home")?;
        let mut book = Book::load(&root)?;
        assert!(book.auto);
        assert_eq!(book.active, 0);
        assert!(book.contains_code(&original.code));
        let work = pair();
        book.devices.push(Device {
            name: "Рабочий ПК".into(),
            folder: "1".repeat(32),
            pair: Some(work.clone()),
        });
        book.active = 1;
        book.save(&root)?;
        let second = book.history(&root, 1)?;
        assert!(second.list()?.is_empty());
        second.add_text("office")?;
        let mut reloaded = Book::load(&root)?;
        assert!(reloaded.contains_code(&original.code));
        assert!(reloaded.contains_code(&work.code));
        assert_eq!(reloaded.active, 1);
        assert_eq!(
            reloaded.history(&root, 0)?.list()?[0].text.as_deref(),
            Some("home")
        );
        assert_eq!(
            reloaded.history(&root, 1)?.list()?[0].text.as_deref(),
            Some("office")
        );
        reloaded.devices[1].pair = None;
        reloaded.save(&root)?;
        assert!(!Book::load(&root)?.contains_code(&work.code));
        assert_eq!(second.list()?.len(), 1);
        assert_eq!(root.list()?.len(), 1);
        Ok(())
    }
    #[test]
    fn refuse_duplicate_codes_and_history_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Store::open(dir.path().to_owned())?;
        let mut book = Book::load(&root)?;
        let first = pair();
        book.devices[0].pair = Some(first.clone());
        book.devices.push(Device {
            name: "Офис".into(),
            folder: "f".repeat(32),
            pair: Some(first),
        });
        assert!(book.save(&root).is_err());
        book.devices[1].pair = Some(pair());
        book.devices[1].folder = "../".into();
        assert!(book.save(&root).is_err());
        assert!(!root.0.join("pair.json").exists());
        Ok(())
    }
}
