use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Values {
    pub keep_in_tray: bool,
    pub transparent: bool,
    pub dark: bool,
}

impl Default for Values {
    fn default() -> Self {
        Self { keep_in_tray: true, transparent: true, dark: false }
    }
}

pub struct Settings(Mutex<Values>);

fn path() -> PathBuf {
    schema_core::store::default_path().with_file_name("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let values = std::fs::read(path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self(Mutex::new(values))
    }

    pub fn get(&self) -> Values {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn update(&self, change: impl FnOnce(&mut Values)) -> Values {
        let mut values = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        change(&mut values);
        let _ = save(&values);
        *values
    }
}

fn save(values: &Values) -> std::io::Result<()> {
    let file = path();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, serde_json::to_vec_pretty(values)?)
}
