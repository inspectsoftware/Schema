use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::hotkey::{self, Hotkey};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Values {
    pub keep_in_tray: bool,
    pub transparent: bool,
    pub dark: bool,
    pub hover_preview: bool,
    pub animations: bool,
    #[serde(deserialize_with = "hotkey::lenient")]
    pub hotkey: Hotkey,
}

impl Values {
    pub fn keeping_hotkey_of(self, current: Values) -> Self {
        Self { hotkey: current.hotkey, ..self }
    }
}

impl Default for Values {
    fn default() -> Self {
        Self {
            keep_in_tray: true,
            transparent: true,
            dark: false,
            hover_preview: true,
            animations: true,
            hotkey: Hotkey::default(),
        }
    }
}

pub fn windows_transparency_enabled() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let (mut enabled, mut size) = (1u32, size_of::<u32>() as u32);
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut enabled).cast()),
            Some(&mut size),
        )
    };
    enabled != 0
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

#[cfg(test)]
mod tests {
    use super::Values;
    use crate::hotkey::Hotkey;

    #[test]
    fn settings_saved_before_a_field_existed_take_its_default() {
        let values: Values = serde_json::from_str(r#"{"dark":true}"#).unwrap();
        assert!(values.dark && values.animations && values.hover_preview);
        assert!(serde_json::from_str::<Values>("{}").unwrap().animations);
    }

    #[test]
    fn a_missing_or_damaged_hotkey_falls_back_without_touching_other_settings() {
        for file in [
            r#"{"dark":true}"#,
            r#"{"dark":true,"hotkey":"x","unknown":1}"#,
            r#"{"dark":true,"hotkey":{"ctrl":false,"alt":false,"shift":false,"win":false,"tab":false,"key":83}}"#,
            r#"{"dark":true,"hotkey":{"ctrl":false,"alt":true,"shift":false,"win":false,"tab":false,"key":99999}}"#,
        ] {
            let values: Values = serde_json::from_str(file).unwrap();
            assert!(values.dark && values.hotkey == Hotkey::default(), "{file}");
        }
    }

    #[test]
    fn a_saved_hotkey_survives_a_round_trip_and_changes_to_other_settings() {
        let hotkey = Hotkey { tab: true, alt: false, ..Hotkey::default() };
        let saved = serde_json::to_string(&Values { hotkey, ..Values::default() }).unwrap();
        let current: Values = serde_json::from_str(&saved).unwrap();
        assert!(current.hotkey == hotkey);
        let merged = Values { dark: true, ..Values::default() }.keeping_hotkey_of(current);
        assert!(merged.dark && merged.hotkey == hotkey);
    }
}
