#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engine;
mod hotkey;
mod settings;
mod shell;

use settings::Settings;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Emitter, Manager, WebviewWindow, WebviewWindowBuilder, WindowEvent};

fn main() {
    tauri::Builder::default()
        .manage(engine::Engine::start())
        .manage(Settings::load())
        .setup(|app| {
            let handle = app.handle().clone();
            hotkey::install(move || {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || toggle_overlay(&app));
            });
            tray(app)?;
            if !std::env::args().any(|arg| arg == "--tray") {
                show_main(app.handle());
            }
            if let Some(overlay) = app.get_webview_window("overlay") {
                set_memory_target(&overlay, true);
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
            WindowEvent::Destroyed if window.label() == "main" && !window.state::<Settings>().keep_in_tray() => {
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
    let _ = overlay.center();
    let _ = overlay.show();
    let _ = overlay.set_focus();
    let _ = overlay.emit_to("overlay", "overlay-shown", ());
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
    let show = MenuItem::with_id(app, "show", "Open Schema", true, None::<&str>)?;
    let keep_in_tray = app.state::<Settings>().keep_in_tray();
    let keep = CheckMenuItem::with_id(app, "keep", "Keep running in tray when closed", true, keep_in_tray, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let mut builder = TrayIconBuilder::new()
        .tooltip("Schema  (Tab+S)")
        .menu(&Menu::with_items(app, &[&show, &keep, &separator, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "keep" => {
                let _ = app.state::<Settings>().toggle_keep_in_tray();
            }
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
