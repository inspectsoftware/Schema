use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering::SeqCst};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, PostMessageW, WM_HOTKEY, WM_KEYDOWN,
    WM_SYSKEYDOWN,
};

use crate::input_thread::Hook;

static CHORD_KEY: AtomicU16 = AtomicU16::new(0);
static TAB_HELD: AtomicBool = AtomicBool::new(false);
static CHORD_USED: AtomicBool = AtomicBool::new(false);
static LAST_TAB_MS: AtomicU32 = AtomicU32::new(0);
static KEY_DOWN: AtomicBool = AtomicBool::new(false);
static KEY_SWALLOWED: AtomicBool = AtomicBool::new(false);

const TAB_STALE_AFTER_MS: u32 = 1500;

pub fn install(key: u16) -> windows::core::Result<Hook> {
    CHORD_KEY.store(key, SeqCst);
    for flag in [&TAB_HELD, &CHORD_USED, &KEY_DOWN, &KEY_SWALLOWED] {
        flag.store(false, SeqCst);
    }
    Hook::install(on_key)
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let key = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if key.flags.0 & LLKHF_INJECTED.0 == 0 && swallow(key, down) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn swallow(key: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let vk = VIRTUAL_KEY(key.vkCode as u16);
    match (vk, down) {
        (VK_TAB, true) => {
            if !TAB_HELD.load(SeqCst) {
                if other_modifier_held() {
                    return false;
                }
                TAB_HELD.store(true, SeqCst);
                CHORD_USED.store(false, SeqCst);
            }
            LAST_TAB_MS.store(key.time, SeqCst);
            true
        }
        (VK_TAB, false) => {
            if !TAB_HELD.swap(false, SeqCst) {
                return false;
            }
            if !CHORD_USED.load(SeqCst) {
                press(&[(VK_TAB, 0, KEYBD_EVENT_FLAGS(0)), (VK_TAB, 0, KEYEVENTF_KEYUP)]);
            }
            true
        }
        (_, true) if vk.0 == CHORD_KEY.load(SeqCst) => {
            if KEY_DOWN.swap(true, SeqCst) {
                return KEY_SWALLOWED.load(SeqCst);
            }
            let chord = tab_held(key.time);
            KEY_SWALLOWED.store(chord, SeqCst);
            if chord {
                CHORD_USED.store(true, SeqCst);
                let _ = unsafe { PostMessageW(None, WM_HOTKEY, WPARAM(0), LPARAM(0)) };
            }
            chord
        }
        (_, false) if vk.0 == CHORD_KEY.load(SeqCst) => {
            KEY_DOWN.store(false, SeqCst);
            KEY_SWALLOWED.swap(false, SeqCst)
        }
        (_, true) if !CHORD_USED.load(SeqCst) && tab_held(key.time) => {
            TAB_HELD.store(false, SeqCst);
            let flags = if key.flags.0 & LLKHF_EXTENDED.0 != 0 { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            press(&[(VK_TAB, 0, KEYBD_EVENT_FLAGS(0)), (vk, key.scanCode as u16, flags)]);
            true
        }
        _ => false,
    }
}

fn tab_held(now_ms: u32) -> bool {
    let held = TAB_HELD.load(SeqCst) && is_fresh(now_ms, LAST_TAB_MS.load(SeqCst));
    if !held {
        TAB_HELD.store(false, SeqCst);
    }
    held
}

fn is_fresh(now_ms: u32, last_tab_ms: u32) -> bool {
    now_ms.wrapping_sub(last_tab_ms) < TAB_STALE_AFTER_MS
}

fn other_modifier_held() -> bool {
    [VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN].iter().any(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0)
}

fn press(keys: &[(VIRTUAL_KEY, u16, KEYBD_EVENT_FLAGS)]) {
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(vk, scan, flags)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
        .collect();
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::is_fresh;

    #[test]
    fn tab_goes_stale_without_repeats() {
        assert!(is_fresh(1_200, 1_000));
        assert!(!is_fresh(3_000, 1_000));
        assert!(is_fresh(5, u32::MAX - 5));
    }
}
