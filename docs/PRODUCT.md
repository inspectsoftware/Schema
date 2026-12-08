# Product

<!-- impeccable:product-schema 1 -->

## Platform

web (Tauri 2 / WebView2 on Windows)

## Users

Windows users who want to find and launch any file, folder or program instantly, from anywhere, without touching the mouse. They summon the search overlay with Tab+S, type, and act in a second or two.

## Product Purpose

System-wide file and program search with a global Tab+S overlay. Success is: keybind, a few characters, Enter, and the overlay is gone.

## Positioning

A Rust in-memory index answers queries over millions of files in about 2 ms, with a compact query language (`ext:`, `type:`, `in:`, `size:`, `modified:`) and native Explorer actions (open, run as admin, show in folder, copy, drag out, the real context menu).

## Constraints

- Overlay is a transparent, frameless, always-on-top window; the main window is optional.
- Keyboard first: arrows, Enter, Ctrl+Enter, Esc must cover the core loop.
- Low memory: the UI must stay light (plain HTML/CSS/JS today, Svelte later).
- Follows the system light/dark theme.

## Decisions

- Overlay visual direction (2026-12-08): rounded search bar, single-line results, detail pane with quick actions (prototype variant D, a mix of the "Bar" and "Fluent" variants). Chosen over a Fluent grouped panel, a minimal bar alone, and a top drop-down console.
