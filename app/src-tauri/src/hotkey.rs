use serde::{Deserialize, Deserializer, Serialize};
use windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::input_thread::InputThread;
use crate::tab_hook;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub tab: bool,
    pub key: u16,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self { ctrl: false, alt: true, shift: false, win: false, tab: false, key: VK_S.0 }
    }
}

impl Hotkey {
    pub fn is_allowed(self) -> bool {
        if !(1..=254).contains(&self.key) || is_modifier(self.key) {
            return false;
        }
        let modified = self.ctrl || self.alt || self.win;
        if self.tab {
            return !modified && !self.shift && self.key != VK_TAB.0;
        }
        modified || (VK_F1.0..=VK_F24.0).contains(&self.key)
    }

    pub fn label(self) -> String {
        let mut parts: Vec<String> =
            [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win"), (self.tab, "Tab")]
                .into_iter()
                .filter(|(held, _)| *held)
                .map(|(_, name)| name.to_string())
                .collect();
        if self.key != 0 {
            parts.push(key_name(self.key));
        }
        parts.join("+")
    }

    fn modifiers(self) -> HOT_KEY_MODIFIERS {
        [(self.ctrl, MOD_CONTROL), (self.alt, MOD_ALT), (self.shift, MOD_SHIFT), (self.win, MOD_WIN)]
            .into_iter()
            .filter(|(held, _)| *held)
            .fold(MOD_NOREPEAT, |all, (_, modifier)| all | modifier)
    }
}

pub fn lenient<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Hotkey, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok().filter(|hotkey: &Hotkey| hotkey.is_allowed()).unwrap_or_default())
}

pub fn is_modifier(key: u16) -> bool {
    matches!(
        VIRTUAL_KEY(key),
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_LWIN | VK_RWIN
    )
}

pub fn bind(hotkey: Hotkey, on_press: impl Fn() + Send + 'static) -> Result<InputThread, String> {
    let bound = if hotkey.tab {
        InputThread::run(move || tab_hook::install(hotkey.key), on_press)
    } else {
        InputThread::run(move || Registration::new(hotkey), on_press)
    };
    bound.map_err(|error| {
        if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
            format!("{} is already used by Windows or another program", hotkey.label())
        } else {
            error.message()
        }
    })
}

const REGISTRATION_ID: i32 = 1;

struct Registration;

impl Registration {
    fn new(hotkey: Hotkey) -> windows::core::Result<Self> {
        unsafe { RegisterHotKey(None, REGISTRATION_ID, hotkey.modifiers(), hotkey.key.into()) }.map(|()| Self)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterHotKey(None, REGISTRATION_ID) };
    }
}

fn key_name(key: u16) -> String {
    let name = match VIRTUAL_KEY(key) {
        VIRTUAL_KEY(0x30..=0x39 | 0x41..=0x5A) => return char::from(key as u8).to_string(),
        VIRTUAL_KEY(0x60..=0x69) => return format!("Num {}", key - VK_NUMPAD0.0),
        VIRTUAL_KEY(0x70..=0x87) => return format!("F{}", key - VK_F1.0 + 1),
        VK_BACK => "Backspace",
        VK_TAB => "Tab",
        VK_RETURN => "Enter",
        VK_PAUSE => "Pause",
        VK_CAPITAL => "Caps Lock",
        VK_ESCAPE => "Esc",
        VK_SPACE => "Space",
        VK_PRIOR => "Page Up",
        VK_NEXT => "Page Down",
        VK_END => "End",
        VK_HOME => "Home",
        VK_LEFT => "Left",
        VK_UP => "Up",
        VK_RIGHT => "Right",
        VK_DOWN => "Down",
        VK_SNAPSHOT => "Print Screen",
        VK_INSERT => "Insert",
        VK_DELETE => "Delete",
        VK_APPS => "Menu",
        VK_MULTIPLY => "Num *",
        VK_ADD => "Num +",
        VK_SUBTRACT => "Num -",
        VK_DECIMAL => "Num .",
        VK_DIVIDE => "Num /",
        VK_NUMLOCK => "Num Lock",
        VK_SCROLL => "Scroll Lock",
        VK_VOLUME_MUTE => "Mute",
        VK_VOLUME_DOWN => "Volume Down",
        VK_VOLUME_UP => "Volume Up",
        VK_MEDIA_NEXT_TRACK => "Next Track",
        VK_MEDIA_PREV_TRACK => "Previous Track",
        VK_MEDIA_STOP => "Stop Media",
        VK_MEDIA_PLAY_PAUSE => "Play/Pause",
        _ => return layout_character(key).map_or_else(|| format!("Key {key}"), String::from),
    };
    name.to_string()
}

const DEAD_KEY: u32 = 0x8000_0000;

fn layout_character(key: u16) -> Option<char> {
    let code = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_CHAR) } & !DEAD_KEY;
    char::from_u32(code).filter(|c| !c.is_control() && !c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Hotkey = Hotkey { ctrl: false, alt: false, shift: false, win: false, tab: false, key: 0 };

    #[test]
    fn allows_combinations_function_keys_and_tab() {
        for hotkey in [
            Hotkey::default(),
            Hotkey { ctrl: true, shift: true, key: VK_SPACE.0, ..NONE },
            Hotkey { win: true, key: VK_J.0, ..NONE },
            Hotkey { ctrl: true, key: VK_TAB.0, ..NONE },
            Hotkey { key: VK_F9.0, ..NONE },
            Hotkey { shift: true, key: VK_F24.0, ..NONE },
            Hotkey { tab: true, key: VK_S.0, ..NONE },
        ] {
            assert!(hotkey.is_allowed(), "{hotkey:?}");
        }
    }

    #[test]
    fn refuses_typing_keys_and_broken_values() {
        for hotkey in [
            NONE,
            Hotkey { key: VK_S.0, ..NONE },
            Hotkey { shift: true, key: VK_S.0, ..NONE },
            Hotkey { key: VK_TAB.0, ..NONE },
            Hotkey { alt: true, ..NONE },
            Hotkey { alt: true, key: 999, ..NONE },
            Hotkey { alt: true, key: VK_LSHIFT.0, ..NONE },
            Hotkey { tab: true, ctrl: true, key: VK_S.0, ..NONE },
            Hotkey { tab: true, key: VK_TAB.0, ..NONE },
        ] {
            assert!(!hotkey.is_allowed(), "{hotkey:?}");
        }
    }

    #[test]
    fn labels_read_like_the_keyboard() {
        assert_eq!(Hotkey::default().label(), "Alt+S");
        assert_eq!(Hotkey { tab: true, key: VK_S.0, ..NONE }.label(), "Tab+S");
        assert_eq!(Hotkey { ctrl: true, shift: true, key: VK_F5.0, ..NONE }.label(), "Ctrl+Shift+F5");
        assert_eq!(Hotkey { win: true, key: VK_NUMPAD1.0, ..NONE }.label(), "Win+Num 1");
        assert_eq!(Hotkey { alt: true, key: 0xE8, ..NONE }.label(), "Alt+Key 232");
        assert_eq!(Hotkey { ctrl: true, alt: true, ..NONE }.label(), "Ctrl+Alt");
    }

    #[test]
    fn a_taken_shortcut_is_an_error_until_it_is_released() {
        let hotkey = Hotkey { ctrl: true, alt: true, shift: true, key: VK_F24.0, ..NONE };
        let first = bind(hotkey, || {}).unwrap();
        let error = bind(hotkey, || {}).err().unwrap();
        assert_eq!(error, "Ctrl+Alt+Shift+F24 is already used by Windows or another program");
        drop(first);
        assert!(bind(hotkey, || {}).is_ok());
    }
}
