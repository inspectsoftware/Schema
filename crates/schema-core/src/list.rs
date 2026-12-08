use std::path::Path;

#[derive(Clone, Copy)]
pub(crate) struct Item {
    name: (u32, u32),
    lower: (u32, u32),
    pub is_dir: bool,
    pub size: u64,
    pub mtime: u32,
}

#[derive(Default)]
pub(crate) struct Listing {
    names: String,
    lowers: Vec<u8>,
    pub items: Vec<Item>,
}

impl Listing {
    pub fn name(&self, item: &Item) -> &str {
        &self.names[item.name.0 as usize..(item.name.0 + item.name.1) as usize]
    }

    pub fn lower(&self, item: &Item) -> &[u8] {
        &self.lowers[item.lower.0 as usize..(item.lower.0 + item.lower.1) as usize]
    }

    fn clear(&mut self) {
        self.names.clear();
        self.lowers.clear();
        self.items.clear();
    }

    fn add(&mut self, name: &str, is_dir: bool, is_link: bool, size: u64, mtime: u32) {
        if name == "." || name == ".." {
            return;
        }
        let name_at = self.names.len() as u32;
        self.names.push_str(name);
        let lower_at = self.lowers.len() as u32;
        if name.is_ascii() {
            self.lowers.extend(name.bytes().map(|b| b.to_ascii_lowercase()));
        } else {
            self.lowers.extend_from_slice(name.to_lowercase().as_bytes());
        }
        self.items.push(Item {
            name: (name_at, name.len() as u32),
            lower: (lower_at, self.lowers.len() as u32 - lower_at),
            is_dir: is_dir && !is_link,
            size: if is_dir { 0 } else { size },
            mtime,
        });
    }

    pub fn read(&mut self, dir: &Path) {
        self.clear();
        platform::read(self, dir);
        let mut items = std::mem::take(&mut self.items);
        items.sort_unstable_by(|a, b| self.lower(a).cmp(self.lower(b)));
        self.items = items;
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO,
        FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileFullDirectoryInfo,
        GetFileInformationByHandleEx, OPEN_EXISTING,
    };

    use super::Listing;

    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const FILETIME_UNIX_EPOCH: i64 = 116_444_736_000_000_000;

    struct Handle(windows_sys::Win32::Foundation::HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    thread_local! {
        static BUFFER: std::cell::RefCell<Vec<u64>> = std::cell::RefCell::new(vec![0; 8192]);
        static NAME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }

    fn extended(dir: &Path) -> Vec<u16> {
        let raw: Vec<u16> = dir.as_os_str().encode_wide().collect();
        let is_drive_path = raw.len() >= 2 && raw[1] == b':' as u16;
        let prefix: &[u16] = if is_drive_path { &[92, 92, 63, 92] } else { &[] };
        prefix.iter().copied().chain(raw).chain([0]).collect()
    }

    pub fn read(out: &mut Listing, dir: &Path) {
        let path = extended(dir);
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return;
        }
        let handle = Handle(handle);
        BUFFER.with_borrow_mut(|buffer| {
            let bytes = (buffer.len() * 8) as u32;
            while unsafe { GetFileInformationByHandleEx(handle.0, FileFullDirectoryInfo, buffer.as_mut_ptr().cast(), bytes) } != 0 {
                let base = buffer.as_ptr().cast::<u8>();
                let mut offset = 0usize;
                loop {
                    let info = unsafe { &*base.add(offset).cast::<FILE_FULL_DIR_INFO>() };
                    let units = info.FileNameLength as usize / 2;
                    let wide = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), units) };
                    NAME.with_borrow_mut(|name| {
                        name.clear();
                        name.extend(char::decode_utf16(wide.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
                        let is_reparse = info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
                        let is_link = is_reparse && matches!(info.EaSize, IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT);
                        let seconds = (info.LastWriteTime - FILETIME_UNIX_EPOCH) / 10_000_000;
                        out.add(
                            name,
                            info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
                            is_link,
                            info.EndOfFile.max(0) as u64,
                            seconds.clamp(0, u32::MAX as i64) as u32,
                        );
                    });
                    if info.NextEntryOffset == 0 {
                        break;
                    }
                    offset += info.NextEntryOffset as usize;
                }
            }
        });
    }
}

#[cfg(not(windows))]
mod platform {
    use std::path::Path;
    use std::time::UNIX_EPOCH;

    use super::Listing;

    pub fn read(out: &mut Listing, dir: &Path) {
        let Ok(read) = std::fs::read_dir(dir) else { return };
        for entry in read.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let md = entry.metadata().ok();
            let size = md.as_ref().map_or(0, |md| md.len());
            let mtime = md.and_then(|md| md.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            let mtime = mtime.map_or(0, |d| d.as_secs().min(u32::MAX as u64) as u32);
            out.add(&entry.file_name().to_string_lossy(), kind.is_dir(), kind.is_symlink(), size, mtime);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_std_listing() {
        let dir = std::env::temp_dir().join(format!("schema-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sub Dir")).unwrap();
        std::fs::write(dir.join("B.txt"), b"12345").unwrap();
        std::fs::write(dir.join("ä.bin"), b"").unwrap();
        let mut listing = Listing::default();
        listing.read(&dir);
        let seen: Vec<(String, bool, u64)> =
            listing.items.iter().map(|item| (listing.name(item).to_string(), item.is_dir, item.size)).collect();
        assert_eq!(seen, [("B.txt".into(), false, 5), ("Sub Dir".into(), true, 0), ("ä.bin".into(), false, 0)]);
        let modified = std::fs::metadata(dir.join("B.txt")).unwrap().modified().unwrap();
        let expected = modified.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as u32;
        assert_eq!(listing.items[0].mtime, expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
