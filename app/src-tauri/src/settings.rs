use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    keep_in_tray: bool,
}

impl Default for Stored {
    fn default() -> Self {
        Self { keep_in_tray: true }
    }
}

pub struct Settings {
    keep_in_tray: AtomicBool,
}

fn path() -> PathBuf {
    schema_core::store::default_path().with_file_name("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let stored: Stored =
            std::fs::read(path()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { keep_in_tray: AtomicBool::new(stored.keep_in_tray) }
    }

    pub fn keep_in_tray(&self) -> bool {
        self.keep_in_tray.load(Relaxed)
    }

    pub fn toggle_keep_in_tray(&self) -> std::io::Result<()> {
        let keep_in_tray = !self.keep_in_tray.fetch_xor(true, Relaxed);
        let file = path();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, serde_json::to_vec_pretty(&Stored { keep_in_tray })?)
    }
}
