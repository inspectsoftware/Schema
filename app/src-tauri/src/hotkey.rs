use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_S, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, MSG, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

static ON_CHORD: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static TAB_HELD: AtomicBool = AtomicBool::new(false);
static CHORD_USED: AtomicBool = AtomicBool::new(false);

pub fn install(on_chord: impl Fn() + Send + Sync + 'static) {
    if ON_CHORD.set(Box::new(on_chord)).is_err() {
        return;
    }
    std::thread::spawn(|| unsafe {
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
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
            if TAB_HELD.load(SeqCst) {
                return true;
            }
            if other_modifier_held() {
                return false;
            }
            TAB_HELD.store(true, SeqCst);
            CHORD_USED.store(false, SeqCst);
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
        (VK_S, true) if TAB_HELD.load(SeqCst) => {
            if CHORD_USED.swap(true, SeqCst) {
                return true;
            }
            if let Some(on_chord) = ON_CHORD.get() {
                on_chord();
            }
            true
        }
        (VK_S, false) => TAB_HELD.load(SeqCst) && CHORD_USED.load(SeqCst),
        (_, true) if TAB_HELD.load(SeqCst) && !CHORD_USED.load(SeqCst) => {
            TAB_HELD.store(false, SeqCst);
            let flags = if key.flags.0 & LLKHF_EXTENDED.0 != 0 { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            press(&[(VK_TAB, 0, KEYBD_EVENT_FLAGS(0)), (vk, key.scanCode as u16, flags)]);
            true
        }
        _ => false,
    }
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
