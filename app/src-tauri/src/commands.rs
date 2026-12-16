use std::fs::{self, File};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use schema_core::{Query, Usage};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, State, WebviewWindow};
use windows::Win32::UI::Shell::{SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos};
use windows::core::{HSTRING, PCWSTR};

use crate::HotkeyState;
use crate::engine::Engine;
use crate::hotkey::Hotkey;
use crate::settings::{Settings, Values};
use crate::startup::Startup;

type Outcome<T = ()> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    modified: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    total: usize,
    items: Vec<Item>,
    millis: f64,
    indexed: usize,
    indexing: bool,
}

#[tauri::command(async)]
pub fn search(engine: State<'_, Engine>, query: String, limit: Option<usize>) -> SearchResponse {
    let started = Instant::now();
    let index = engine.index.read();
    let results = index.search(&Query::parse(&query), limit.unwrap_or(200));
    let items = results
        .ids
        .iter()
        .map(|&id| Item {
            path: index.path(id),
            name: index.name(id).to_string(),
            is_dir: index.is_dir(id),
            size: index.size(id),
            modified: index.modified(id),
        })
        .collect();
    SearchResponse {
        total: results.total,
        items,
        millis: started.elapsed().as_secs_f64() * 1000.0,
        indexed: index.len(),
        indexing: engine.is_indexing(),
    }
}

fn shell_execute(path: &str, verb: &str) -> Outcome {
    let (verb, file) = (HSTRING::from(verb), HSTRING::from(path));
    let folder = HSTRING::from(Path::new(path).parent().unwrap_or(Path::new("")).as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(folder.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(text)
}

#[tauri::command]
pub fn open(path: String) -> Outcome {
    shell_execute(&path, "open")
}

#[tauri::command]
pub fn open_with(path: String) -> Outcome {
    shell_execute(&path, "openas")
}

#[tauri::command]
pub fn run_as_admin(path: String) -> Outcome {
    shell_execute(&path, "runas")
}

#[tauri::command]
pub fn properties(path: String) -> Outcome {
    shell_execute(&path, "properties")
}

#[tauri::command]
pub fn reveal(path: String) -> Outcome {
    Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn().map(drop).map_err(text)
}

#[tauri::command]
pub fn open_terminal(path: String) -> Outcome {
    let path = Path::new(&path);
    let dir = if path.is_dir() { path } else { path.parent().ok_or("no parent folder")? };
    Command::new("wt")
        .arg("-d")
        .arg(dir)
        .spawn()
        .or_else(|_| Command::new("cmd").args(["/C", "start", "cmd"]).current_dir(dir).spawn())
        .map(drop)
        .map_err(text)
}

#[tauri::command]
pub fn copy_text(text: String) -> Outcome {
    clipboard_win::set_clipboard_string(&text).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn copy_files(paths: Vec<String>) -> Outcome {
    let _clipboard = clipboard_win::Clipboard::new_attempts(10).map_err(text)?;
    clipboard_win::raw::set_file_list(&paths).map_err(text)
}

#[tauri::command(async)]
pub fn rename(engine: State<'_, Engine>, path: String, new_name: String) -> Outcome<String> {
    let new_name = new_name.trim();
    if new_name.is_empty() || new_name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(format!("\"{new_name}\" is not a valid file name"));
    }
    let target = Path::new(&path).with_file_name(new_name);
    let target_text = target.to_string_lossy().into_owned();
    if target.exists() && !target_text.eq_ignore_ascii_case(&path) {
        return Err(format!("{target_text} already exists"));
    }
    fs::rename(&path, &target).map_err(text)?;
    engine.index.write().rename(&path, &target_text);
    Ok(target_text)
}

#[tauri::command(async)]
pub fn delete(engine: State<'_, Engine>, paths: Vec<String>, permanent: bool) -> Outcome {
    if permanent {
        for path in &paths {
            let md = fs::symlink_metadata(path).map_err(text)?;
            let removed = if md.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path).or_else(|_| fs::remove_dir(path))
            };
            removed.map_err(|e| format!("{path}: {e}"))?;
        }
    } else {
        trash::delete_all(&paths).map_err(text)?;
    }
    let mut index = engine.index.write();
    paths.iter().for_each(|path| index.remove(path));
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    path: String,
    is_dir: bool,
    bytes: u64,
    files: u64,
    dirs: u64,
    created: i64,
    modified: i64,
    accessed: i64,
    readonly: bool,
    hidden: bool,
    system: bool,
}

fn unix(time: std::io::Result<SystemTime>) -> i64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

#[tauri::command(async)]
pub fn details(engine: State<'_, Engine>, path: String) -> Outcome<Details> {
    let md = fs::symlink_metadata(&path).map_err(text)?;
    let usage = if md.is_dir() {
        engine.index.read().usage(&path).unwrap_or_default()
    } else {
        Usage { bytes: md.len(), files: 1, dirs: 0 }
    };
    let attributes = md.file_attributes();
    Ok(Details {
        is_dir: md.is_dir(),
        bytes: usage.bytes,
        files: usage.files,
        dirs: usage.dirs,
        created: unix(md.created()),
        modified: unix(md.modified()),
        accessed: unix(md.accessed()),
        readonly: attributes & 0x1 != 0,
        hidden: attributes & 0x2 != 0,
        system: attributes & 0x4 != 0,
        path,
    })
}

#[tauri::command(async)]
pub fn hash(path: String) -> Outcome<String> {
    let mut file = File::open(&path).map_err(text)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(text)?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn hwnd(window: &WebviewWindow) -> Outcome<windows::Win32::Foundation::HWND> {
    Ok(windows::Win32::Foundation::HWND(window.hwnd().map_err(text)?.0 as _))
}

#[tauri::command]
pub fn shell_menu(window: WebviewWindow, path: String) -> Outcome {
    crate::shell::context_menu(hwnd(&window)?, &path).map_err(text)
}

#[tauri::command]
pub fn drag_out(window: WebviewWindow, path: String) -> Outcome {
    crate::shell::drag_out(hwnd(&window)?, &path).map_err(text)
}

#[tauri::command]
pub fn settings(settings: State<'_, Settings>) -> Values {
    settings.get()
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) {
    crate::hide_overlay(&app);
}

#[tauri::command]
pub fn update_settings(app: AppHandle, values: Values) -> Values {
    crate::update_settings(&app, values)
}

#[tauri::command]
pub fn hotkey(app: AppHandle) -> HotkeyState {
    crate::hotkey_state(&app)
}

#[tauri::command]
pub fn record_hotkey(app: AppHandle, window: WebviewWindow) -> Outcome {
    crate::record_hotkey(&app, window.label())
}

#[tauri::command]
pub fn cancel_hotkey_recording(app: AppHandle) {
    crate::stop_recording(&app);
}

#[tauri::command]
pub fn reset_hotkey(app: AppHandle) {
    crate::change_hotkey(&app, Hotkey::default());
}

const MAX_ENTRIES: usize = 2000;
const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
const DIRECTORY: u32 = 0x10;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    modified: i64,
    hidden: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    path: String,
    name: String,
    parent: Option<String>,
    entries: Vec<Entry>,
    total: usize,
}

#[tauri::command(async)]
pub fn list_folder(path: String) -> Outcome<Folder> {
    read_folder(&path, MAX_ENTRIES)
}

fn read_folder(path: &str, max: usize) -> Outcome<Folder> {
    let dir = Path::new(path);
    let mut entries: Vec<Entry> = fs::read_dir(dir)
        .map_err(text)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let md = entry.metadata().ok()?;
            let attributes = md.file_attributes();
            let is_dir = attributes & DIRECTORY != 0;
            Some(Entry {
                path: entry.path().to_string_lossy().into_owned(),
                name: entry.file_name().to_string_lossy().into_owned(),
                is_dir,
                size: if is_dir { 0 } else { md.len() },
                modified: unix(md.modified()),
                hidden: attributes & HIDDEN_OR_SYSTEM != 0,
            })
        })
        .collect();
    sort_entries(&mut entries);
    let total = entries.len();
    entries.truncate(max);
    Ok(Folder {
        name: dir.file_name().map_or_else(|| path.to_string(), |name| name.to_string_lossy().into_owned()),
        parent: parent_of(path),
        path: path.to_string(),
        entries,
        total,
    })
}

fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
}

fn parent_of(path: &str) -> Option<String> {
    Path::new(path).parent().map(|parent| parent.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn set_bounds(window: WebviewWindow, x: i32, y: i32, width: i32, height: i32) -> Outcome {
    unsafe { SetWindowPos(hwnd(&window)?, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE) }.map_err(text)
}

#[tauri::command]
pub fn startup() -> Startup {
    crate::startup::state()
}

#[tauri::command]
pub fn set_startup(enabled: bool) -> Outcome<Startup> {
    crate::startup::set(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("schema-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(folder: &Folder) -> Vec<&str> {
        folder.entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn lists_folders_first_then_names_ignoring_case() {
        let dir = temp_folder("sort");
        fs::create_dir(dir.join("zeta")).unwrap();
        fs::create_dir(dir.join("Alpha")).unwrap();
        for file in ["b.txt", "A.txt", "c.txt"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        let folder = read_folder(&dir.to_string_lossy(), MAX_ENTRIES).unwrap();
        assert_eq!(names(&folder), ["Alpha", "zeta", "A.txt", "b.txt", "c.txt"]);
        assert!(folder.entries[0].is_dir && !folder.entries[2].is_dir);
        assert_eq!(folder.entries[2].size, 1);
        assert_eq!(folder.parent, parent_of(&dir.to_string_lossy()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_entries_but_keeps_the_total() {
        let dir = temp_folder("cap");
        for i in 0..5 {
            fs::write(dir.join(format!("{i}.txt")), "").unwrap();
        }
        let folder = read_folder(&dir.to_string_lossy(), 3).unwrap();
        assert_eq!((folder.entries.len(), folder.total), (3, 5));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn flags_hidden_files() {
        let dir = temp_folder("hidden");
        let file = dir.join("secret.txt");
        fs::write(&file, "").unwrap();
        Command::new("attrib").arg("+h").arg(&file).status().unwrap();
        let folder = read_folder(&dir.to_string_lossy(), MAX_ENTRIES).unwrap();
        assert!(folder.entries[0].hidden);
        Command::new("attrib").arg("-h").arg(&file).status().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_folder_is_an_error() {
        assert!(read_folder(r"C:\definitely\not\here", MAX_ENTRIES).is_err());
    }

    #[test]
    fn drive_root_has_no_parent() {
        assert_eq!(parent_of(r"C:\"), None);
        assert_eq!(parent_of(r"C:\Users"), Some(r"C:\".to_string()));
    }
}
