# Schema

Instant file, folder and program search for Windows. Press **Tab+S** anywhere, type a few letters, hit **Enter**.

Schema keeps every file name on your drives in a compact in-memory index and answers a query in about 2 ms, even with millions of files. It follows changes live, starts searching the moment it launches, and gives you the actions you would reach for in Explorer without leaving the keyboard.

[![CI](https://github.com/inspectsoftware/Schema/actions/workflows/ci.yml/badge.svg)](https://github.com/inspectsoftware/Schema/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

## Features

- **Global overlay on Tab+S.** One frosted search panel: a best match, then results grouped into apps, folders, documents, media and other files, with quick actions on the selected row. Tab still works normally when you don't press S.
- **Fast.** ~2 ms per query over 2.6 million files, ~170 MB of memory for the engine.
- **Live.** New, renamed and deleted files show up without a rescan. The index is saved to disk, so search works instantly after a restart.
- **A small query language.** Filter by extension, type, folder, size and age.
- **Explorer actions.** Open, run as administrator, show in folder, copy path or file, rename, Recycle Bin, SHA-256, Windows Properties, the full Explorer context menu, and drag results into any app.
- **Light on resources.** Tauri + WebView2 instead of Electron; near-zero CPU when idle.

## Query language

| Query | Finds |
|---|---|
| `chrome` | Names containing "chrome". Programs and exact names rank first |
| `annual report` | Every word must match, in any order |
| `"annual report"` | The exact phrase |
| `*.pdf` or `ext:pdf,docx` | By extension |
| `type:image` | `app` `image` `video` `audio` `doc` `archive` `code` `folder` `file` |
| `in:downloads` or `projects\src` | Path contains |
| `size:>100mb` / `size:<1kb` | By size (`b` `kb` `mb` `gb` `tb`) |
| `modified:<7d` / `modified:>1y` | By age (`h` `d` `w` `mo` `y`) |

Filters combine: `report ext:pdf in:work modified:<30d`.

## Keyboard

| Key | Action |
|---|---|
| `Tab+S` | Show or hide the overlay |
| `↑` `↓` | Move the selection |
| `Enter` | Open |
| `Ctrl+Enter` | Show in folder |
| `Ctrl+Shift+Enter` | Run as administrator |
| `Ctrl+Shift+C` | Copy path |
| `Esc` | Close the overlay (clear the search in the main window) |

Right-click a result for everything else.

## Install

Download `Schema-<version>-setup.exe` from the [latest release](https://github.com/inspectsoftware/Schema/releases/latest) and run it. No admin rights needed.

Or build from source:

**Requirements:** Windows 10 or 11, [Rust](https://rustup.rs) 1.85 or newer, and the WebView2 runtime (preinstalled on Windows 11 and current Windows 10).

```powershell
git clone https://github.com/inspectsoftware/Schema
cd Schema
cargo run --release -p schema
```

Schema opens its main window and puts an icon in the system tray. The first run indexes all fixed drives in the background; search works while it runs.

Closing the main window keeps Schema running in the tray, so Tab+S keeps working. The tray menu has **Search** to open the overlay with the mouse, **Open Schema** and **Quit**. Only one copy runs at a time: starting Schema again brings up its window instead.

| Flag | Effect |
|---|---|
| `--tray` | Start in the tray without opening the main window |
| `--search` | Open the search overlay (also works while Schema is already running, e.g. from a shortcut) |

### Settings

Click the gear in the bottom bar of the window or the overlay:

| Setting | Default | |
|---|---|---|
| Transparent windows | On | Frosted glass background, even when Windows transparency effects are off (Acrylic on Windows 11 22H2+ when they are on) |
| Dark theme | Off | Light is the default, whatever the Windows theme |
| Keep running in the tray | On | Off: closing the main window quits Schema |

Settings are saved in `%LOCALAPPDATA%\Schema\settings.json`.

### Installer

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
cargo build --release -p schema
iscc installer\schema.iss
```

This writes `target\installer\Schema-<version>-setup.exe`. It installs per user without admin rights (an all-users install is offered too), can start Schema at sign-in in the tray, closes a running copy before upgrading or uninstalling, and warns if the WebView2 runtime is missing. Uninstalling also removes the index and settings in `%LOCALAPPDATA%\Schema`.

## Command line

The engine also ships a small CLI, handy for testing and benchmarks:

```powershell
cargo run --release -p schema-core --bin schema-cli -- index          # crawl all fixed drives and save the index
cargo run --release -p schema-core --bin schema-cli -- search chrome  # query the saved index
cargo run --release -p schema-core --bin schema-cli -- refresh        # rescan in place
cargo run --release -p schema-core --bin schema-cli -- bench          # latency per query type
```

The index lives in `%LOCALAPPDATA%\Schema\index.bin`.

## Project layout

```
crates/schema-core   search engine library and CLI (no UI)
app/src-tauri        desktop app: tray, overlay window, Tab+S hook, shell actions
app/ui               the interface (plain HTML, CSS and JS)
installer            Inno Setup script
docs                 architecture notes and design context
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the index, refresh and hotkey work, and measured performance.

## Development

```powershell
cargo test -p schema-core
cargo clippy --workspace
```

## Roadmap

- File icons and previews in the results, settings (hotkey, excluded folders), themes.
- NTFS MFT and USN journal reader when running elevated: index 1M files in about a second and catch changes made while the app was closed.
- Wildcard and regex queries, `-exclude` terms, content search for text files, recent/frequent boosting.
- Duplicate finder, big-file view, prebuilt installer and auto-update.

## License

[MIT](LICENSE)
