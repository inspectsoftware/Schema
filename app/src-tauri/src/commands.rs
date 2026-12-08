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
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use crate::engine::Engine;
use crate::settings::{Settings, Values};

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
pub fn update_settings(app: AppHandle, values: Values) -> Values {
    crate::update_settings(&app, values)
}
