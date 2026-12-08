#[cfg(windows)]
pub fn background(on: bool) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END,
    };
    let mode = if on { THREAD_MODE_BACKGROUND_BEGIN } else { THREAD_MODE_BACKGROUND_END };
    unsafe { SetThreadPriority(GetCurrentThread(), mode) };
}

#[cfg(not(windows))]
pub fn background(_on: bool) {}

pub fn foreground<T>(work: impl FnOnce() -> T) -> T {
    background(false);
    let result = work();
    background(true);
    result
}
