# Product

<!-- impeccable:product-schema 1 -->

## Platform

web (Tauri 2 / WebView2 on Windows)

## Users

Windows users who want to find and launch any file, folder or program instantly, from anywhere, without touching the mouse. They summon the search overlay with Alt+S, or a shortcut of their own, type, and act in a second or two.

## Product Purpose

System-wide file and program search with a global overlay on Alt+S. Success is: keybind, a few characters, Enter, and the overlay is gone.

## Positioning

A Rust in-memory index answers queries over millions of files in about 2 ms, with a compact query language (`ext:`, `type:`, `in:`, `size:`, `modified:`) and native Explorer actions (open, run as admin, show in folder, copy, drag out, the real context menu).

## Constraints

- Overlay is a transparent, frameless, always-on-top window; the main window is optional.
- Keyboard first: arrows, Enter, Ctrl+Enter, Esc must cover the core loop.
- Low memory: the UI must stay light (plain HTML, CSS and JS, no build step).
- Light theme by default and frosted glass always, whatever the Windows appearance settings; both can be changed in the settings panel.

## Decisions

- Overlay visual direction (2026-12-08): one frosted Fluent panel with a search box, a best match, then results grouped into apps, folders, documents, media and other files, with inline actions on the selected row (prototype variant E). Replaced variant D (pill search bar and detail pane), which read as a plain square on Windows 10.
- Appearance (2026-12-08): Schema ignores the Windows theme and transparency settings; it is light and frosted by default, with a settings panel behind a gear in the bottom bar. The main window has its own title bar inside the UI.
- Search shortcut (2026-12-16): Alt+S for everyone, including people upgrading from Tab+S, and any other shortcut can be recorded in the settings. Tab + a key stays possible. If the shortcut is already taken, Schema says so in the tray and the settings and never takes it by force.
