#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engine;
mod hotkey;
mod icons;
mod input_thread;
mod recorder;
mod settings;
mod shell;
mod startup;
mod tab_hook;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use hotkey::Hotkey;
use input_thread::InputThread;
use recorder::Progress;
use serde::Serialize;
use settings::{Settings, Values};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::window::{Effect, EffectsBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use tauri::{App, AppHandle, DeviceEventFilter, Emitter, Manager, PhysicalPosition, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry};

const RAW_INPUT_WOULD_SILENCE_OUR_KEYBOARD_HOOKS: DeviceEventFilter = DeviceEventFilter::Always;

fn main() {
    icons::register(tauri::Builder::default())
        .device_event_filter(RAW_INPUT_WOULD_SILENCE_OUR_KEYBOARD_HOOKS)
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|arg| arg == "--search") {
                toggle_overlay(app);
            } else {
                show_main(app);
            }
        }))
        .manage(engine::Engine::start())
        .manage(Settings::load())
        .manage(Hotkeys::default())
        .setup(|app| {
            tray(app)?;
            let _ = bind_hotkey(app.handle(), app.state::<Settings>().get().hotkey);
            announce_hotkey(app.handle(), None);
            if let Some(overlay) = app.get_webview_window("overlay") {
                set_memory_target(&overlay, true);
                apply_effect(&overlay, app.state::<Settings>().get().transparent);
                round_corners(&overlay);
            }
            let args: Vec<String> = std::env::args().collect();
            if args.iter().any(|arg| arg == "--search") {
                toggle_overlay(app.handle());
            } else if !args.iter().any(|arg| arg == "--tray") {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                stop_recording(window.app_handle());
                if window.label() == "overlay" {
                    hide_overlay(window.app_handle());
                }
            }
            WindowEvent::Resized(_) if window.label() == "overlay" => {
                if let Some(overlay) = window.app_handle().get_webview_window("overlay") {
                    round_corners(&overlay);
                }
            }
            WindowEvent::Destroyed if window.label() == "main" && !window.state::<Settings>().get().keep_in_tray => {
                window.app_handle().exit(0);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::open,
            commands::open_with,
            commands::run_as_admin,
            commands::properties,
            commands::reveal,
            commands::open_terminal,
            commands::copy_text,
            commands::copy_files,
            commands::rename,
            commands::delete,
            commands::details,
            commands::hash,
            commands::shell_menu,
            commands::drag_out,
            commands::settings,
            commands::update_settings,
            commands::list_folder,
            commands::set_bounds,
            commands::startup,
            commands::hide_overlay,
            commands::set_startup,
            commands::hotkey,
            commands::record_hotkey,
            commands::cancel_hotkey_recording,
            commands::reset_hotkey,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start Schema");
}

static HIDE_GENERATION: AtomicU64 = AtomicU64::new(0);
static HIDING: AtomicBool = AtomicBool::new(false);
const FADE_OUT: Duration = Duration::from_millis(100);

fn toggle_overlay(app: &AppHandle) {
    let Some(overlay) = app.get_webview_window("overlay") else { return };
    if overlay.is_visible().unwrap_or(false) && !HIDING.load(Ordering::SeqCst) {
        hide_overlay(app);
        return;
    }
    HIDE_GENERATION.fetch_add(1, Ordering::SeqCst);
    HIDING.store(false, Ordering::SeqCst);
    set_memory_target(&overlay, false);
    place_overlay(&overlay);
    let _ = overlay.show();
    let _ = overlay.set_focus();
    let _ = overlay.emit_to("overlay", "overlay-shown", ());
}

fn hide_overlay(app: &AppHandle) {
    let Some(overlay) = app.get_webview_window("overlay") else { return };
    if !overlay.is_visible().unwrap_or(false) || HIDING.swap(true, Ordering::SeqCst) {
        return;
    }
    if !app.state::<Settings>().get().animations {
        finish_hide(&overlay);
        return;
    }
    let generation = HIDE_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = overlay.emit_to("overlay", "overlay-hiding", ());
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FADE_OUT);
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if HIDE_GENERATION.load(Ordering::SeqCst) == generation
                && let Some(overlay) = handle.get_webview_window("overlay")
            {
                finish_hide(&overlay);
            }
        });
    });
}

fn finish_hide(overlay: &WebviewWindow) {
    HIDING.store(false, Ordering::SeqCst);
    let _ = overlay.hide();
    set_memory_target(overlay, true);
    let _ = overlay.emit_to("overlay", "overlay-hidden", ());
}

fn place_overlay(overlay: &WebviewWindow) {
    let (Ok(Some(monitor)), Ok(size)) = (overlay.current_monitor(), overlay.outer_size()) else {
        let _ = overlay.center();
        return;
    };
    let (origin, area) = (monitor.position(), monitor.size());
    let x = origin.x + (area.width as i32 - size.width as i32) / 2;
    let y = origin.y + area.height as i32 / 5;
    let _ = overlay.set_position(PhysicalPosition::new(x, y));
}

fn acrylic_available() -> bool {
    windows_version::OsVersion::current().build >= 22621 && settings::windows_transparency_enabled()
}

fn apply_effect(window: &WebviewWindow, transparent: bool) {
    let effect = if acrylic_available() { Effect::Acrylic } else { Effect::Blur };
    if window.label() == "main" {
        keep_blur_inside_the_client_area(window, transparent);
    }
    let _ = window.set_effects(transparent.then(|| EffectsBuilder::new().effect(effect).build()));
}

fn keep_blur_inside_the_client_area(main: &WebviewWindow, transparent: bool) {
    use windows::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
    let Ok(handle) = main.hwnd() else { return };
    let (hwnd, subclass) = (HWND(handle.0), Some(maximize_to_work_area as _));
    let blurred = transparent && !acrylic_available();
    let _ = main.set_shadow(!blurred);
    let _ = unsafe {
        if blurred { SetWindowSubclass(hwnd, subclass, 1, 0) } else { RemoveWindowSubclass(hwnd, subclass, 1) }
    };
}

const WINDOWS_ADDS_A_FRAME_UNLESS_SHORTER_BY: i32 = 1;

unsafe extern "system" fn maximize_to_work_area(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
    use windows::Win32::UI::Shell::DefSubclassProc;
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOSIZE, WINDOWPOS, WM_WINDOWPOSCHANGING};
    unsafe {
        let result = DefSubclassProc(hwnd, message, wparam, lparam);
        if message == WM_WINDOWPOSCHANGING {
            let next = &mut *(lparam.0 as *mut WINDOWPOS);
            let target = RECT { left: next.x, top: next.y, right: next.x + next.cx, bottom: next.y + next.cy };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let known = GetMonitorInfoW(MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST), &mut info).as_bool();
            let work = info.rcWork;
            let overhangs = target.left < work.left && target.top < work.top && target.right > work.right && target.bottom > work.bottom;
            if known && overhangs && !next.flags.contains(SWP_NOSIZE) {
                (next.x, next.y) = (work.left, work.top);
                (next.cx, next.cy) = (work.right - work.left, work.bottom - work.top - WINDOWS_ADDS_A_FRAME_UNLESS_SHORTER_BY);
            }
        }
        result
    }
}

pub fn update_settings(app: &AppHandle, values: Values) -> Values {
    let values = app.state::<Settings>().update(|current| *current = values.keeping_hotkey_of(*current));
    for window in app.webview_windows().values() {
        apply_effect(window, values.transparent);
    }
    let _ = app.emit("settings-changed", values);
    values
}

#[derive(Default)]
struct Hotkeys {
    binding: Mutex<Option<InputThread>>,
    recorder: Mutex<Option<InputThread>>,
}

struct SearchItem(MenuItem<Wry>);

#[derive(Clone, Serialize)]
pub struct HotkeyState {
    label: String,
    custom: bool,
    active: bool,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
struct Recording {
    held: String,
    refused: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn bind_hotkey(app: &AppHandle, hotkey: Hotkey) -> Result<(), String> {
    let hotkeys = app.state::<Hotkeys>();
    let mut binding = lock(&hotkeys.binding);
    *binding = None;
    let handle = app.clone();
    *binding = Some(hotkey::bind(hotkey, move || {
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || toggle_overlay(&app));
    })?);
    Ok(())
}

pub fn change_hotkey(app: &AppHandle, hotkey: Hotkey) {
    let previous = app.state::<Settings>().get().hotkey;
    let error = bind_hotkey(app, hotkey).err();
    if error.is_some() {
        let _ = bind_hotkey(app, previous);
    } else {
        app.state::<Settings>().update(|current| current.hotkey = hotkey);
    }
    announce_hotkey(app, error);
}

pub fn hotkey_state(app: &AppHandle) -> HotkeyState {
    let hotkey = app.state::<Settings>().get().hotkey;
    HotkeyState {
        label: hotkey.label(),
        custom: hotkey != Hotkey::default(),
        active: lock(&app.state::<Hotkeys>().binding).is_some(),
        error: None,
    }
}

fn announce_hotkey(app: &AppHandle, error: Option<String>) {
    let state = HotkeyState { error, ..hotkey_state(app) };
    let (item, tooltip) = if state.active {
        (format!("Search  ({})", state.label), format!("Schema  ({})", state.label))
    } else {
        ("Search".into(), format!("Schema  ({} is used by another program)", state.label))
    };
    let _ = app.state::<SearchItem>().0.set_text(item);
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_tooltip(Some(tooltip));
    }
    let _ = app.emit("hotkey-changed", state);
}

pub fn record_hotkey(app: &AppHandle, window: &str) -> Result<(), String> {
    stop_recording(app);
    let (handle, window) = (app.clone(), window.to_string());
    let recorder = recorder::start(move |progress| {
        let (app, window) = (handle.clone(), window.clone());
        let _ = handle.run_on_main_thread(move || on_recorded(&app, &window, progress));
    })?;
    *lock(&app.state::<Hotkeys>().recorder) = Some(recorder);
    Ok(())
}

fn on_recorded(app: &AppHandle, window: &str, progress: Progress) {
    if lock(&app.state::<Hotkeys>().recorder).is_none() {
        return;
    }
    let recording = match progress {
        Progress::Held(held) => Recording { held, refused: false },
        Progress::Refused => Recording { held: String::new(), refused: true },
        Progress::Done(picked) => {
            stop_recording(app);
            if let Some(hotkey) = picked {
                change_hotkey(app, hotkey);
            }
            return;
        }
    };
    let _ = app.emit_to(window, "hotkey-recording", recording);
}

pub fn stop_recording(app: &AppHandle) {
    if lock(&app.state::<Hotkeys>().recorder).take().is_some() {
        let _ = app.emit("hotkey-recording", None::<Recording>);
    }
}

const CORNER_RADIUS: f64 = 8.0;

fn round_corners(overlay: &WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    let (Ok(handle), Ok(size), Ok(scale)) = (overlay.hwnd(), overlay.inner_size(), overlay.scale_factor()) else { return };
    let hwnd = HWND(handle.0);
    unsafe {
        if windows_version::OsVersion::current().build >= 22000 {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&DWMWCP_ROUND as *const DWM_WINDOW_CORNER_PREFERENCE).cast(), 4);
        } else {
            let diameter = (CORNER_RADIUS * 2.0 * scale).round() as i32;
            let region = CreateRoundRectRgn(0, 0, size.width as i32 + 1, size.height as i32 + 1, diameter, diameter);
            SetWindowRgn(hwnd, Some(region), true);
        }
    }
}

fn show_main(app: &AppHandle) {
    let main = app.get_webview_window("main").or_else(|| {
        let config = app.config().app.windows.iter().find(|w| w.label == "main")?;
        WebviewWindowBuilder::from_config(app, config).ok()?.build().ok()
    });
    if let Some(main) = main {
        apply_effect(&main, app.state::<Settings>().get().transparent);
        let _ = main.unminimize();
        let _ = main.show();
        let _ = main.set_focus();
    }
}

fn set_memory_target(window: &WebviewWindow, low: bool) {
    let _ = window.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
        };
        use windows_core::Interface;
        let level =
            if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        if let Ok(core) = webview.controller().CoreWebView2().and_then(|core| core.cast::<ICoreWebView2_19>()) {
            let _ = core.SetMemoryUsageTargetLevel(level);
        }
    });
}

const TRAY: &str = "tray";

fn tray(app: &App) -> tauri::Result<()> {
    let search = MenuItem::with_id(app, "search", "Search", true, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Open Schema", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .menu(&Menu::with_items(app, &[&search, &show, &separator, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "search" => toggle_overlay(app),
            "show" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    app.manage(SearchItem(search));
    Ok(())
}
