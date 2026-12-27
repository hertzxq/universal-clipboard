use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub time: u64,
    pub text: Option<String>,
}
pub fn valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::getrandom(&mut b).expect("OS randomness");
    b
}
impl Item {
    pub fn check(&self) -> Result<()> {
        if !valid(&self.id)
            || self.name.len() > 1024
            || self.name.trim().is_empty()
            || self.name.contains(['/', '\\', '\0'])
            || self
                .text
                .as_ref()
                .is_some_and(|s| s.len() > 1024 || self.size > 1048576)
        {
            return Err("Некорректная запись".into());
        }
        Ok(())
    }
}
#[derive(Clone)]
pub struct Store(pub PathBuf, Arc<AtomicBool>, Arc<AtomicBool>);
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
impl Store {
    fn changed(&self) {
        self.1.store(true, Ordering::Release);
        self.2.store(true, Ordering::Release);
    }
    pub fn needs_refresh(&self) -> bool {
        self.1.swap(false, Ordering::AcqRel)
    }
    pub fn needs_sync(&self) -> bool {
        self.2.swap(false, Ordering::AcqRel)
    }
    pub fn retry(&self) {
        self.2.store(true, Ordering::Release)
    }
}
impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(root.join("removed"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self(
            root,
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(true)),
        ))
    }
    pub fn clear_partial_files(&self) -> Result<()> {
        for entry in fs::read_dir(&self.0)? {
            let path = entry?.path();
            if path.extension().is_some_and(|x| x == "part")
                && path.file_stem().and_then(|x| x.to_str()).is_some_and(valid)
            {
                fs::remove_dir_all(path)?;
            }
        }
        Ok(())
    }
    pub fn data(&self, id: &str) -> PathBuf {
        self.0.join(id).join("data")
    }
    pub fn removed(&self, id: &str) -> bool {
        self.0.join("removed").join(id).exists()
    }
    pub fn delete(&self, id: &str) -> Result<()> {
        if !valid(id) {
            return Err("Недопустимый ID".into());
        }
        File::create(self.0.join("removed").join(id))?.sync_all()?;
        self.changed();
        match fs::remove_dir_all(self.0.join(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
    pub fn list(&self) -> Result<Vec<Item>> {
        let mut rows = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            let path = entry?.path();
            let id = path.file_name().unwrap().to_string_lossy();
            if !valid(&id) || self.removed(&id) {
                continue;
            }
            let Ok(bytes) = fs::read(path.join("meta.json")) else {
                continue;
            };
            if let Ok(item) = serde_json::from_slice::<Item>(&bytes) {
                if item.id == id && item.check().is_ok() && path.join("data").is_file() {
                    rows.push(item)
                }
            }
        }
        rows.sort_by(|a, b| b.time.cmp(&a.time).then(a.id.cmp(&b.id)));
        Ok(rows)
    }
    pub fn add(
        &self,
        name: String,
        text: Option<String>,
        size: u64,
        write: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        let item = Item {
            id: format!("{:032x}", u128::from_le_bytes(random())),
            name,
            text,
            size,
            time: SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64,
        };
        self.commit(&item, write)
    }
    pub fn add_text(&self, s: &str) -> Result<()> {
        if s.is_empty() || s.len() > 1048576 {
            return Err("Текст должен занимать от 1 байта до 1 МиБ".into());
        }
        self.add(
            "Текст.txt".into(),
            Some(s.chars().take(240).collect()),
            s.len() as u64,
            |f| Ok(f.write_all(s.as_bytes())?),
        )
    }
    pub fn import(&self, path: &Path) -> Result<()> {
        if !path.is_file() {
            return Err("Папку сначала упакуйте в ZIP".into());
        }
        let mut src = File::open(path)?;
        self.add(
            path.file_name().unwrap().to_string_lossy().into(),
            None,
            src.metadata()?.len(),
            |f| {
                io::copy(&mut src, f)?;
                Ok(())
            },
        )
    }
    pub fn commit(&self, item: &Item, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
        item.check()?;
        let tmp = self.0.join(format!("{}.part", item.id));
        fs::create_dir(&tmp)?;
        let res = (|| {
            let mut f = File::create(tmp.join("data"))?;
            write(&mut f)?;
            if f.metadata()?.len() != item.size {
                return Err("Передан неполный файл".into());
            }
            f.sync_all()?;
            drop(f);
            let mut meta = File::create(tmp.join("meta.json"))?;
            meta.write_all(&serde_json::to_vec(item)?)?;
            meta.sync_all()?;
            drop(meta);
            if self.removed(&item.id) {
                return Err("Запись удалена".into());
            }
            fs::rename(&tmp, self.0.join(&item.id))?;
            self.changed();
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_dir_all(tmp);
        }
        res
    }
}
