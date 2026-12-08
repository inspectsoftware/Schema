#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engine;
mod hotkey;
mod settings;
mod shell;

use settings::Settings;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::window::{Effect, EffectsBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WebviewWindowBuilder, WindowEvent};

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|arg| arg == "--search") {
                toggle_overlay(app);
            } else {
                show_main(app);
            }
        }))
        .manage(engine::Engine::start())
        .manage(Settings::load())
        .setup(|app| {
            let handle = app.handle().clone();
            hotkey::install(move || {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || toggle_overlay(&app));
            });
            tray(app)?;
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
            WindowEvent::Focused(false) if window.label() == "overlay" => {
                let _ = window.hide();
                if let Some(overlay) = window.app_handle().get_webview_window("overlay") {
                    set_memory_target(&overlay, true);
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
        ])
        .run(tauri::generate_context!())
        .expect("failed to start Schema");
}

fn toggle_overlay(app: &AppHandle) {
    let Some(overlay) = app.get_webview_window("overlay") else { return };
    if overlay.is_visible().unwrap_or(false) {
        let _ = overlay.hide();
        set_memory_target(&overlay, true);
        return;
    }
    set_memory_target(&overlay, false);
    place_overlay(&overlay);
    let _ = overlay.show();
    let _ = overlay.set_focus();
    let _ = overlay.emit_to("overlay", "overlay-shown", ());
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

fn apply_effect(overlay: &WebviewWindow, transparent: bool) {
    let effect = if windows_version::OsVersion::current().build >= 22621 { Effect::Acrylic } else { Effect::Blur };
    let _ = overlay.set_effects(transparent.then(|| EffectsBuilder::new().effect(effect).build()));
}

const CORNER_RADIUS: f64 = 8.0;

fn round_corners(overlay: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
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

fn change_setting(app: &AppHandle, id: &str) {
    let values = app.state::<Settings>().update(|values| match id {
        "keep" => values.keep_in_tray = !values.keep_in_tray,
        "transparent" => values.transparent = !values.transparent,
        _ => values.dark = !values.dark,
    });
    if let Some(overlay) = app.get_webview_window("overlay") {
        apply_effect(&overlay, values.transparent);
    }
    let _ = app.emit("settings-changed", values);
}

fn show_main(app: &AppHandle) {
    let main = app.get_webview_window("main").or_else(|| {
        let config = app.config().app.windows.iter().find(|w| w.label == "main")?;
        WebviewWindowBuilder::from_config(app, config).ok()?.build().ok()
    });
    if let Some(main) = main {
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

fn tray(app: &App) -> tauri::Result<()> {
    let search = MenuItem::with_id(app, "search", "Search  (Tab+S)", true, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Open Schema", true, None::<&str>)?;
    let values = app.state::<Settings>().get();
    let keep = CheckMenuItem::with_id(app, "keep", "Keep running in tray when closed", true, values.keep_in_tray, None::<&str>)?;
    let transparent = CheckMenuItem::with_id(app, "transparent", "Transparent overlay", true, values.transparent, None::<&str>)?;
    let dark = CheckMenuItem::with_id(app, "dark", "Dark theme", true, values.dark, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let (top, bottom) = (PredefinedMenuItem::separator(app)?, PredefinedMenuItem::separator(app)?);
    let mut builder = TrayIconBuilder::new()
        .tooltip("Schema  (Tab+S)")
        .menu(&Menu::with_items(app, &[&search, &show, &top, &keep, &transparent, &dark, &bottom, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "search" => toggle_overlay(app),
            "show" => show_main(app),
            id @ ("keep" | "transparent" | "dark") => change_setting(app, id),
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
    Ok(())
}
