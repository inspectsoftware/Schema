use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, HHOOK, HOOKPROC, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_QUIT,
};

pub struct InputThread {
    id: u32,
    thread: Option<JoinHandle<()>>,
}

impl InputThread {
    pub fn run<Grab>(
        grab: impl FnOnce() -> windows::core::Result<Grab> + Send + 'static,
        on_hotkey: impl Fn() + Send + 'static,
    ) -> windows::core::Result<Self> {
        let (ready, grabbed) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut msg = MSG::default();
            let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
            let _grab = match grab() {
                Ok(grab) => grab,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                if msg.message == WM_HOTKEY {
                    on_hotkey();
                }
            }
        });
        let id = grabbed.recv().unwrap_or_else(|_| Err(windows::core::Error::empty()))?;
        Ok(Self { id, thread: Some(thread) })
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct Hook(HHOOK);

impl Hook {
    pub fn install(on_key: KeyProc) -> windows::core::Result<Self> {
        let on_key: HOOKPROC = Some(on_key);
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, on_key, None, 0) }.map(Self)
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

type KeyProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> windows::Win32::Foundation::LRESULT;
