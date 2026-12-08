mod index;
mod list;
mod priority;
mod query;
pub mod store;
pub mod watch;

pub use index::{Index, Results, Usage, refresh, refresh_tree};
pub use notify::RecommendedWatcher;
pub use query::{Query, Range};

use std::path::PathBuf;
use std::sync::Arc;

pub type SharedIndex = Arc<parking_lot::RwLock<Index>>;

#[cfg(windows)]
pub fn fixed_drives() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
pub fn fixed_drives() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}
