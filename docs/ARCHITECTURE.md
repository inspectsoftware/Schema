# Architecture

## Components

```
crates/schema-core     engine library (no UI)
  index.rs             column index, search, in-place refresh + compaction, live mutations, folder sizes
  list.rs              fast native directory listing into a reusable per-thread buffer
  priority.rs          background-mode threads (raised to normal while holding the index lock)
  query.rs             query language
  store.rs             snapshot save/load (atomic write, validated load)
  watch.rs             filesystem watcher -> index mutations
  bin/schema-cli.rs    CLI: index, search, refresh, bench
app/src-tauri          desktop app
  engine.rs            load snapshot -> watch -> background in-place refresh -> save
  commands.rs          every action the UI can call
  hotkey.rs            search shortcut: what is allowed, its name, RegisterHotKey
  tab_hook.rs          low-level keyboard hook for Tab + key shortcuts
  recorder.rs          records a new shortcut with a temporary keyboard hook
  input_thread.rs      one thread per shortcut or recorder, released when dropped
  settings.rs          settings.json next to the index
  startup.rs           Start with Windows: HKCU Run value + Task Manager's StartupApproved state
  icons.rs             icon:// protocol: shell icons rendered on background threads, cached as PNG
  shell.rs             native Explorer context menu + drag out
app/ui                 the interface: one HTML file, no build step
```

## Tech choices

| Layer | Choice | Why |
|---|---|---|
| Search engine | Rust library `schema-core` | Native speed, no GC pauses, safe threading. |
| Index | In-memory column store: ~23 bytes per file in parallel arrays, all lowercase names in one NUL-separated buffer, original capitalization as 1 bit per character, a 2-byte extension ID per file, parent pointers instead of full paths | 2.6M files in ~150 MB. One SIMD pass over the name buffer answers a query. |
| Parallelism | `rayon` | Search: 32K-entry chunks across all cores, each keeping only its best results. Refresh: its own pool of up to 8 threads in Windows background mode (low CPU and I/O priority). |
| Substring match | `memchr::memmem` (SIMD) | Fastest substring search available in Rust. |
| Live updates | `notify` (ReadDirectoryChangesW) | The index follows creates, deletes and renames with no rescans and no admin rights. |
| Snapshot | Binary file in `%LOCALAPPDATA%\Schema\index.bin`, streamed in on load | Search works the moment the app starts. A background refresh updates the index in place (no second copy), then compacts it. |
| Directory listing | `GetFileInformationByHandleEx(FileFullDirectoryInfo)`, 64 KB batches | Fewer kernel calls than `std::fs::read_dir` and no 8.3 short names. |
| Desktop shell | Tauri 2 | Rust backend plus a web UI in WebView2: about a 10 MB binary instead of Electron's 150 MB. Tray, transparent frameless windows and an installer built in. |
| Search shortcut | `RegisterHotKey` (`windows` crate) | Windows reports a shortcut that is already taken, and no keyboard hook runs. |
| Tab + key shortcuts | Low-level keyboard hook, installed only while such a shortcut is set | Tab is not a modifier, so `RegisterHotKey` cannot do Tab+S. The hook swallows Tab, fires on the key, and replays Tab when the key is not pressed. |
| Recording a shortcut | Temporary low-level keyboard hook, removed on finish, Esc or focus loss | Sees every key before Windows and other programs act on it, which the page cannot. Tauri's raw input events are off, because Windows skips our hooks while our own window receives them. |
| OS actions | `windows` (ShellExecuteEx, IContextMenu, SHDoDragDrop), `trash`, `clipboard-win`, `sha2` | Native Explorer behavior: Recycle Bin, real file copy and paste, drag out to any app, the full Explorer right-click menu. |
| File icons | `IShellItemImageFactory` on 3 COM worker threads, encoded with `png`, served over a Tauri async `icon` protocol | Crisp icons at any DPI. One icon per extension is cached; exe, lnk, ico, url and folders get their own. Search never waits for an icon. |
| Motion | CSS transitions with `@starting-style` and `allow-discrete`, the Web Animations API, and a view transition for theme changes, all gated by one `motion` class | Windows' own durations (83/167/250 ms) and easing. No animation library. The overlay window snaps to size and only its content animates, because the glass covers the whole window. It stays smooth with WebView2's GPU off. |
| Folder preview | A pane in the same webview, filled by the `list_folder` command (`std::fs::read_dir`) | Keeps Schema's theme and glass, and reuses the result rows' icons, drag-out and right-click menu. The overlay widens toward the side with room in one `SetWindowPos` call, so the results never move. |
| Start with Windows | `HKCU\...\Run` plus `Explorer\StartupApproved\Run` | Turning it on also clears a Task Manager "disabled" mark, so the switch always matches what Windows does. |

## Windows and appearance

Both windows are frameless and transparent. The frosted look is Tauri's window effect: Blur on Windows 10 (it works even when Windows transparency effects are off) and Acrylic on Windows 11 22H2+ when they are on. Blur fills the whole window, including the invisible resize frame, so with Blur the main window has no frame or shadow, draws its own outline, and maximizes to the work area. The overlay gets rounded corners from DWM on Windows 11 and from a window region on Windows 10, and resizes itself to fit its results. A second launch is forwarded to the running copy by `tauri-plugin-single-instance`.

## Memory

WebView2 runs with `--disable-gpu --in-process-gpu` and an in-process network service. The main window is only created when you open it and is destroyed when closed. The hidden overlay is put into WebView2's low-memory mode.

## Performance

Measured on 2.6M files on C:, 16 threads, NVMe SSD.

| | |
|---|---|
| Typical query (`chrome`, `notepad`, no hits) | 1.5–2 ms |
| Filter queries (`type:image`, `ext:mp4,mkv,avi`, `in:system32`) | 2.5–4 ms |
| Single letter (1.4M hits) | 9–10 ms |
| Engine memory | 168 MB |
| WebView2 in tray (overlay hidden, main window closed) | 4 processes, 78 MB |
| Total in tray | ~245 MB |
| Startup refresh | 35 s CPU (mostly kernel), background priority, in place |
| Idle CPU | ~0 |

The remaining cost is the startup crawl's kernel time (opening ~300K folders). The planned fix is reading the NTFS MFT and USN journal directly, which needs admin rights.
