use std::path::Path;

use serde::Serialize;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Schema");
const MAX_COMMAND_LINE: usize = 260;

#[derive(Clone, Copy, Serialize)]
pub struct Startup {
    pub enabled: bool,
    pub locked: bool,
}

pub fn state() -> Startup {
    match state_in(HKEY_LOCAL_MACHINE) {
        Some(enabled) => Startup { enabled, locked: true },
        None => Startup { enabled: state_in(HKEY_CURRENT_USER).unwrap_or(false), locked: false },
    }
}

pub fn set(enabled: bool) -> Result<Startup, String> {
    if state().locked {
        return Err("Start with Windows is set for all users by the installer".into());
    }
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let line = HSTRING::from(command_line(&exe)?);
        let bytes = (line.len() + 1) * size_of::<u16>();
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(line.as_ptr().cast()), bytes as u32) }
            .ok()
            .map_err(|e| e.message())?;
    } else {
        delete(RUN)?;
    }
    delete(APPROVED)?;
    Ok(state())
}

fn state_in(root: HKEY) -> Option<bool> {
    read(root, RUN).map(|_| approved(read(root, APPROVED).as_deref()))
}

fn read(root: HKEY, key: PCWSTR) -> Option<Vec<u8>> {
    let mut size = 0u32;
    unsafe { RegGetValueW(root, key, NAME, RRF_RT_ANY, None, None, Some(&mut size)) }.ok().ok()?;
    let mut data = vec![0u8; size as usize];
    unsafe { RegGetValueW(root, key, NAME, RRF_RT_ANY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) }
        .ok()
        .ok()?;
    data.truncate(size as usize);
    Some(data)
}

fn delete(key: PCWSTR) -> Result<(), String> {
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME) } {
        status if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND => Ok(()),
        status => status.ok().map_err(|e| e.message()),
    }
}

fn approved(bytes: Option<&[u8]>) -> bool {
    bytes.and_then(|bytes| bytes.first()).is_none_or(|first| first % 2 == 0)
}

fn command_line(exe: &Path) -> Result<String, String> {
    let line = format!("\"{}\" --tray", exe.display());
    if line.encode_utf16().count() > MAX_COMMAND_LINE {
        return Err(format!("The path to Schema is too long for Windows startup ({MAX_COMMAND_LINE} characters at most)"));
    }
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_empty_approval_counts_as_enabled() {
        assert!(approved(None));
        assert!(approved(Some(&[])));
    }

    #[test]
    fn even_first_byte_is_enabled_odd_is_disabled() {
        assert!(approved(Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
        assert!(approved(Some(&[6, 0, 0, 0])));
        assert!(!approved(Some(&[3, 0, 0, 0, 0x10, 0x20, 0, 0, 0, 0, 0, 0])));
        assert!(!approved(Some(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
    }

    #[test]
    fn command_line_quotes_the_path() {
        let line = command_line(Path::new(r"C:\Program Files\Schema\schema.exe")).unwrap();
        assert_eq!(line, r#""C:\Program Files\Schema\schema.exe" --tray"#);
    }

    #[test]
    fn command_line_rejects_long_paths() {
        let long = format!(r"C:\{}\schema.exe", "a".repeat(260));
        assert!(command_line(Path::new(&long)).is_err());
    }
}
