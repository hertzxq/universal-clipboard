use crate::store::{Result, Store};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    pub theme: Theme,
    pub previews: bool,
    pub compact: bool,
    pub auto_update: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            tray: false,
            theme: Theme::System,
            previews: true,
            compact: false,
            auto_update: true,
        }
    }
}

impl Preferences {
    pub fn load(store: &Store) -> Self {
        fs::read(store.0.join("preferences.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let tmp = store.0.join("preferences.new");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, store.0.join("preferences.json"))?;
        Ok(())
    }
}
