<div align="center">

<img src="app/src-tauri/icons/icon.png" width="84" alt="">

# Schema

**Instant file, folder and program search for Windows.**<br>
Press <kbd>Alt</kbd>+<kbd>S</kbd> anywhere, type a few letters, hit <kbd>Enter</kbd>.

[![Download](https://img.shields.io/github/v/release/inspectsoftware/Schema?include_prereleases&label=download&color=005fb8)](https://github.com/inspectsoftware/Schema/releases/latest)
[![CI](https://github.com/inspectsoftware/Schema/actions/workflows/ci.yml/badge.svg)](https://github.com/inspectsoftware/Schema/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4)

<img src="docs/images/demo.gif" width="860" alt="Schema in use, in light and dark theme split along a diagonal: typing “invoice” fills in grouped results live, the arrow keys move the selection, the settings panel opens, then a search for “photo”">

</div>

Schema keeps every file name on your drives in a compact in-memory index and answers a query in about 2 ms, even across millions of files. It follows changes live, works the moment it starts, and puts the Explorer actions you reach for one key away.

## Features

- **Alt+S from anywhere.** A frosted search panel appears over whatever you are doing and disappears when you are done. Prefer another shortcut? Record your own in the settings.
- **Fast.** About 2 ms per query over 2.6 million files, with roughly 170 MB of memory for the engine.
- **Grouped results.** A best match first, then apps, folders, documents, media and other files, so the thing you want is where you expect it.
- **Live.** New, renamed and deleted files show up without a rescan. The index is saved to disk, so search works instantly after a restart.
- **A small query language.** Filter by extension, type, folder, size and age.
- **Explorer actions.** Open, run as administrator, show in folder, copy path or file, rename, Recycle Bin, SHA-256, Windows Properties, the full Explorer context menu, and drag results into any app.
- **Real file icons.** Every result shows its Windows icon, including app and shortcut icons and custom folder icons.
- **Folder preview on hover.** Rest the pointer on a result for 2 seconds and its folder opens in a pane beside the results, with the file highlighted. Open files, step into subfolders, drag out, rename or right-click anything in it. It closes by itself when you move the pointer away.
- **Smooth animations.** Windows-style motion when the overlay opens and closes, results appear, the selection moves, menus and panels open, and the theme changes. Copy actions confirm with a checkmark. One switch turns it all off.
- **Looks like it belongs.** Fluent design, frosted glass even when Windows transparency effects are off, light and dark themes.
- **Light on resources.** Rust and Tauri instead of Electron; near-zero CPU when idle.

<table>
  <tr>
    <td width="50%"><img src="docs/images/overlay-dark.png" alt="The overlay in dark theme searching for “photo”"></td>
    <td width="50%"><img src="docs/images/settings.png" alt="The main window in dark theme with the settings panel open"></td>
  </tr>
  <tr>
    <td align="center">Dark theme, inline actions on the selected result</td>
    <td align="center">Settings, one click away in the bottom bar</td>
  </tr>
</table>

## Install

Download `Schema-<version>-setup.exe` from the [latest release](https://github.com/inspectsoftware/Schema/releases/latest) and run it. It installs for your user only (no admin rights), can start Schema at sign-in, and upgrades earlier versions in place.

Requires Windows 10 or 11 and the Microsoft Edge WebView2 runtime, which comes with Windows 11 and current Windows 10. The installer is not code-signed yet, so SmartScreen may warn on first run: choose **More info → Run anyway**.

The first run indexes all fixed drives in the background. Search works while it runs and results fill in as it goes.

## Using Schema

Press <kbd>Alt</kbd>+<kbd>S</kbd>, type, and press <kbd>Enter</kbd>. That's the whole loop.

<p align="center"><img src="docs/images/overlay.png" width="720" alt="The search overlay searching for “report”: a best match, then apps, folders and documents, with quick actions on the selected row"></p>

The main window (from the Start menu, the desktop icon or the tray) is the same search with more room. Before you type, it shows how many files are indexed and filters you can click to get started.

<p align="center"><img src="docs/images/overlay.png" width="720" alt="The search overlay searching for “report”: a best match, then apps, folders and documents, with quick actions on the selected row"></p>

Closing the window keeps Schema in the tray so <kbd>Alt</kbd>+<kbd>S</kbd> keeps working. The tray menu has **Search**, **Open Schema** and **Quit**. Only one copy runs at a time.

### Query language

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

### Keyboard

| Key | Action |
|---|---|
| <kbd>Alt</kbd>+<kbd>S</kbd> | Show or hide the overlay |
| <kbd>↑</kbd> <kbd>↓</kbd> | Move the selection |
| <kbd>Enter</kbd> | Open |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Show in folder |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Enter</kbd> | Run as administrator |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> | Copy path |
| <kbd>Esc</kbd> | Close the overlay (clear the search in the main window) |

Right-click a result for everything else.

### Settings

Click the gear in the bottom bar:

| Setting | Default | |
|---|---|---|
| Search shortcut | Alt+S | Click it and press the shortcut you want: Ctrl, Alt, Shift or Win with a key, a single F-key, or Tab with a key. It works at once. Schema tells you if Windows or another program already uses it |
| Transparent windows | On | Frosted glass background, even when Windows transparency effects are off (Acrylic on Windows 11 22H2+ when they are on) |
| Dark theme | Off | Light is the default, whatever the Windows theme |
| Start with Windows | Set by the installer | Opens Schema in the tray when you sign in. Matches the Startup apps page in Task Manager and Windows Settings |
| Animations | On | Smooth motion for opening, closing and moving things. Off: everything changes instantly |
| Preview on hover | On | Rest the pointer on a result for 2 seconds to see its folder. Closes when you move the pointer away, or with Esc |
| Keep running in the tray | On | Off: closing the main window quits Schema |

Versions before 0.0.6 used Tab+S. To get it back, record Tab+S as the search shortcut.

The shortcut is taken from every other program while Schema runs. Alt+S is also Send in classic Outlook, for example, so pick another one if you need it there.

Settings are saved in `%LOCALAPPDATA%\Schema\settings.json`, next to the index.

### Command-line flags

| Flag | Effect |
|---|---|
| `--tray` | Start in the tray without opening the main window |
| `--search` | Open the search overlay, also while Schema is already running (handy for a shortcut) |

## Building from source

You need Windows 10 or 11, [Rust](https://rustup.rs) 1.85 or newer, and the WebView2 runtime.

```powershell
git clone https://github.com/inspectsoftware/Schema
cd Schema
cargo run --release -p schema
```

To build the installer, install [Inno Setup 6](https://jrsoftware.org/isinfo.php), then:

```powershell
cargo build --release -p schema
iscc installer\schema.iss
```

This writes `target\installer\Schema-<version>-setup.exe`. It installs per user (an all-users install is offered too), closes a running copy before upgrading or uninstalling, warns if WebView2 is missing, and removes the index and settings on uninstall.

### Command-line engine

The search engine also ships as a small CLI, handy for testing and benchmarks:

```powershell
cargo run --release -p schema-core --bin schema-cli -- index          # crawl all fixed drives and save the index
cargo run --release -p schema-core --bin schema-cli -- search chrome  # query the saved index
cargo run --release -p schema-core --bin schema-cli -- refresh        # rescan in place
cargo run --release -p schema-core --bin schema-cli -- bench          # latency per query type
```

### Project layout

```
crates/schema-core   search engine library and CLI (no UI)
app/src-tauri        desktop app: tray, windows, search shortcut, shell actions, settings
app/ui               the interface: one HTML file, no build step
installer            Inno Setup script
docs                 architecture notes, design context, screenshots
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the index, refresh, live updates and the hotkey work, with measured performance.

### Development

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets
```

## Roadmap

- Smarter ranking: prefer shallow paths, recently used files and installed apps.
- A keyboard shortcut to open the folder preview for the selected result.
- File content previews and excluded folders.
- NTFS MFT and USN journal reader when running elevated: index a million files in about a second and catch changes made while Schema was closed.
- Wildcard and regex queries, `-exclude` terms, content search for text files.
- Duplicate finder and big-file view.
- Code signing and auto-update.

## License

[MIT](LICENSE)
