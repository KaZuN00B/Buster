<div align="center">

<img src="brand/buster-mark.png" alt="Buster" width="96" />

# Buster

**Instant file search for Windows.** Reads the NTFS master file table directly, so every file on your drive is searchable in milliseconds, with thumbnails, type filters and live updates.

[![CI](https://github.com/KaZuN00B/Buster/actions/workflows/ci.yml/badge.svg)](https://github.com/KaZuN00B/Buster/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/KaZuN00B/Buster?include_prereleases)](https://github.com/KaZuN00B/Buster/releases)
![Platform: Windows x64](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078d4)
![Rust](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-orange)

</div>

![Buster showing a thumbnail grid of search results](docs/screenshots/grid.png)

> **Status: preview (latest release v0.6.1).** Buster works, is fast and is used daily, but it is young software and the builds are unsigned. See [what is and is not done](#status-and-roadmap) before relying on it.
>
> **Docs:** [User guide](docs/USER-GUIDE.md) · [Architecture](docs/ARCHITECTURE.md) · [Measured results](docs/RESULTS.md) · [Testing](docs/TESTING.md) · [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md)

## Features

- **Index once.** Buster scans your drives one time. Later starts load the saved index and catch up on what changed while it was closed: 0.12 s instead of 4.6 s for 1.47 million files.
- **Set up your way.** A first-run wizard asks what to index (everything, or only your folders), what to leave out, which drives, the theme and accent color, and how Buster should behave. Run it again any time from Tools.
- **Every drive.** Fixed NTFS drives are read straight from the file table. Everything else (exFAT, FAT32, ReFS, USB sticks, SD cards, optionally mapped network drives) is walked folder by folder and then watched for changes. Drives appear when plugged in and disappear when removed; Settings > Drives lets you switch any drive off.
- **Instant results.** Buster builds its index by parsing the NTFS master file table (MFT) and stays current by reading the USN change journal. Searching 1.4 million files takes 1 to 3 ms on the development machine.
- **Live.** Creating, renaming or deleting a file shows up in results in about 30 ms. If the journal is reset, Buster detects it and re-indexes instead of going stale.
- **Thumbnails.** Photos, videos and PDFs get real previews from the same Windows providers Explorer uses, with file-type icons as a fallback.
- **Explorer-style scaling.** Ctrl + mouse wheel (or trackpad pinch) resizes thumbnails from 16 to 320 px. Below 40 px the view becomes a details list.
- **Type filters.** A Type dropdown with tick boxes for Photos, Videos, Audio, PDF, Word, Excel, PowerPoint, Text and code, Archives, Apps, Folders and your own types; selected filters show as removable tags. Combine them with search text.
- **Search syntax.** Separate words must all match the file name; quotes keep a phrase together. A word containing `\` matches against the full path, for example `users\ .png`. Typed filters turn into chips: `kind:pdf size:>10mb modified:7d created:2025 in:downloads is:hidden`, with completions as you type. **Sort: Best match** puts exact names first.
- **Operators and content.** `!word` leaves a word out, `a|b` accepts either, `*` and `?` make whole-name patterns, `regex:` matches a regular expression. With **Search inside files** switched on (off by default), `content:word` reads text and code files from the disk while the search runs, with progress and a Stop button. Right-click gives the real Windows menu, your own actions (a program run on the chosen files), multi-select copy and export, and Pin; the quick bar lists pinned and recent files.
- **Find what you half remember.** The Narrow button shows which folders, types and years your results come from, and one click adds that as a filter. A search that finds nothing offers what would help ("without this word: 14 results") and says what Buster leaves out on purpose. Saved and recent searches (the star in the search box, Alt + Up/Down) bring back a whole search, filters included.
- **Choose, copy and export.** Ctrl+click or Shift+click several results, copy the files themselves, their paths or names, or export every result as a CSV that opens in Excel.
- **Trust tools.** "Why isn't a file found?", an activity log, pause for live updates, and a map of the folders that fill the index.
- **Quick search bar.** A global shortcut opens a small search box above any program: type, press Enter to open, Ctrl + Enter to show in Explorer, Shift + Enter to copy the path. Best matches come first. It also starts with `Buster.exe --quick` or `--query "text"`.
- **Duplicate finder.** Tools > Find duplicates groups files with the same name and size (or the same name, to find versions) straight from the index in about 0.3 s for 1.4M files, marks the newest copy, and lets you move the older ones to the Recycle Bin. "Verify contents" reads the copies and compares SHA-256 hashes. Nothing is deleted without confirmation, one copy always stays, and Windows asks first if a drive has no Recycle Bin.
- **Size and date filters, largest files.** Filter by size (over 1 MB to over 1 GB, under 100 KB) and modified date (today to older than a year), and sort the whole index by size or date: the largest 100 of 1.4M files appear in about 80 ms.
- **Your own file types.** Browse every extension in your index with file counts and total size (Tools > File types), tick several to create a named type, and use it as a filter button. Hide built-in buttons you never use.
- **Native menu bar and settings.** File, Edit, View, Tools and Help menus with shortcuts, plus a Settings window: light, dark or system theme, accent color, row density, visible columns, default view and sort.
- **Start with Windows, tray and shortcut.** Optional: start at sign-in without a prompt, start in the tray, keep running in the tray when you close the window, a global shortcut to open Buster, and hide hidden and system files.
- **Settings you can see.** Saved as plain JSON in `%APPDATA%\Buster\settings.json` (or next to `Buster.exe` in portable mode).
- **Run without administrator rights.** An optional Windows service (Settings > General > Background service, one permission prompt) reads the file table for the window, so the window itself runs as a normal user and still follows live changes. Without it Buster asks to restart as administrator, as before. Through the service everyone who uses the PC can search every drive, which is why it is opt-in.
- **Work on results.** Drag files out of the list into Explorer, a mail or a chat (copy or link; move only when you allow changes), pin files, and run your own programs on them from the right-click menu (`code -g {path}:{line}` opens a content hit at its line). Rename (F2) and Delete to the Recycle Bin (Ctrl + Delete, after a confirmation) are there too, but off until you switch on Settings > General > Rename and delete files.
- **Preview pane.** The selected file's thumbnail, or for text and code files the first 64 KB as text, with the words of a content search marked and the first match in view. Cloud-only files (OneDrive and similar) are never opened by the preview or by content search, so nothing is downloaded behind your back.
- **Sorting, open / show in folder / copy path**, tray icon.
- **Private by design.** Everything runs locally. Buster makes no network requests and sends no telemetry.

## Screenshots

| Photos, with the preview pane | PDF thumbnails |
|---|---|
| ![Thumbnail grid of photos with the preview pane](docs/screenshots/grid.png) | ![PDF filter with thumbnails](docs/screenshots/pdf.png) |

| Details list with typed filters | Search inside files, with a text preview |
|---|---|
| ![Details list with typed filter chips](docs/screenshots/list.png) | ![Search inside files: matching lines in the list and the text with the words marked](docs/screenshots/content.png) |

| Right-click menu | Quick search bar |
|---|---|
| ![Right-click menu with Pin, the Windows menu, your own action, Rename and Delete](docs/screenshots/menu.png) | ![The quick search bar](docs/screenshots/quick.png) |

| Duplicate finder | Settings: background service |
|---|---|
| ![Duplicate finder](docs/screenshots/duplicates.png) | ![Settings, General, with the background service](docs/screenshots/service.png) |

| Settings: drives | Settings: your own actions |
|---|---|
| ![Settings and drives](docs/screenshots/drives.png) | ![Custom actions](docs/screenshots/actions.png) |

| First-run setup | Settings: indexing |
|---|---|
| ![First-run setup wizard](docs/screenshots/setup.png) | ![Indexing settings](docs/screenshots/indexing.png) |

The screenshots were taken with Buster 0.6.1, by `ui/realapp/screenshots.mjs` (the real app on a generated demo folder) and `ui/browser/screenshots.mjs` (the mock backend, for the settings screens); see [docs/TESTING.md](docs/TESTING.md).

## Install

1. Download `Buster_x.y.z_x64-setup.exe` from the [latest release](https://github.com/KaZuN00B/Buster/releases/latest) and run it.
2. The installer is **not code-signed yet**, so Windows SmartScreen will warn you: choose *More info*, then *Run anyway*. You can verify the download against the SHA-256 checksum published with each release.
3. Start Buster. It needs administrator rights to read the MFT; if you start it normally it shows a screen where you can **install the Buster service** (one prompt, then the window runs without administrator rights) or **restart as administrator**.
4. The first time, a short setup wizard asks what to index and how Buster should look and behave (or skip it to index everything). Buster scans once; every later start is instant.

**Requirements:** Windows 10 or 11 (x64), Microsoft Edge WebView2 runtime (preinstalled on Windows 11; the installer fetches it if missing).

## Usage

| Do this | To get this |
|---|---|
| Start Buster | Lists every file and folder on your drives in name order; filters and sorting apply to the list |
| Type in the search box | Results update on every keystroke |
| `kind:pdf modified:7d` | PDFs changed in the last week (see the user guide for every filter) |
| Press your global shortcut | The quick search bar opens above the current program |
| `report pdf` | Files whose names contain both `report` and `pdf` |
| `users\ .png` | PNG files whose path contains `users\` |
| Open the **Type** dropdown | Tick file types (built-in or your own); selected ones show as tags you can remove |
| Ctrl + scroll over results | Scale thumbnails, or switch to the details list |
| Enter / double-click | Open the file |
| Ctrl + Enter | Show the file in Explorer |
| Esc | Clear the search (back to the full list) |
| Ctrl + D | Find duplicates |
| Ctrl + T | Browse all file types |
| Ctrl + , | Settings |
| Ctrl + P | Preview pane |
| F2 / Ctrl + Delete | Rename / move to the Recycle Bin (only with Settings > General > Rename and delete files on) |
| Drag a result out of the window | Copy the file into Explorer, a mail or a chat |
| Shift + F10 | The Windows (Explorer) menu for the chosen results |

## How it works

```mermaid
flowchart LR
  MFT[(NTFS MFT)] -->|raw volume read| NTFS[buster-ntfs<br/>parse + USN watcher]
  USN[(USN journal)] --> NTFS
  SVC[Background service<br/>same program, runs as system] -. named pipe, when not elevated .-> ENG
  NTFS --> ENG[buster-engine<br/>scan, watch, sessions]
  WALK[buster-walk<br/>folder walk + change watcher<br/>exFAT, FAT32, USB, network] --> ENG
  ENG --> CORE[buster-core<br/>arena index + SIMD scan<br/>RCU overlay]
  CORE --> APP[Tauri app<br/>IPC + events]
  THUMB[buster-thumb<br/>shell thumbnails] --> APP
  APP --> UI[Next.js UI<br/>virtualized list and grid]
```

- **Saved index.** The snapshot is written to one file with the position in each NTFS drive's change journal. The next start loads it, then replays the journal from that position.
- **Index.** A struct-of-arrays snapshot: file names live in one contiguous arena (original and case-folded), records are columns, parents are indexes, and full paths are rebuilt only for visible rows. About 104 bytes per file.
- **Search.** Substring queries use SIMD (`memchr`) over the folded arena, split across threads; prefix queries binary-search a sorted permutation.
- **Updates.** An immutable base plus a small overlay is published with a lock-free pointer swap (`arc_swap`), so searches never wait for writers. The overlay is merged into a fresh base when it grows.
- **More detail.** How the crates fit together is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); the original reasoning and rejected alternatives are in [docs/ADR-0001-architecture.md](docs/ADR-0001-architecture.md).

### Measured on the development machine

Windows 11, 12 logical CPUs, 24 GB RAM, C: with 1.34 million MFT records, release build.

| Measurement | Result |
|---|---|
| Full MFT scan (limited by disk reads) | about 4 s |
| Index memory | about 104 bytes per file (138 MB for 1.34M files) |
| Filename query, first page of 100 | 1 to 3 ms |
| Path-only query such as `busterdemo\` (no name word to scan for) | about 170 ms to count every match; a first page that also has a name word is about 25 ms |
| Worst-case substring scan, synthetic 5M / 10M files | 5.8 ms / 11.5 ms (p95) |
| Start from the saved index (1.47M files), results shown | 0.12 s (4.6 s without it) |
| Saved index file | 159 MB for 1.47M files, written in about 0.8 s when Buster closes |
| Start screen (everything, name order), first page | 0.3 to 4 ms |
| Exact top 100 by size over the whole index | about 80 ms |
| Duplicate scan of the whole index | about 0.34 s (20,580 groups) |
| Folder-walk speed (non-NTFS drives) | about 120,000 items per second warm, 8 threads |
| File change visible in results | about 30 ms (NTFS), about 0.5 s (walked drives) |
| Drive plugged in / removed | indexed or dropped in about 3 to 4 s |
| MFT parser vs. a directory walk (scratch volume, 4,906 items incl. hard links) | 0 missing |

These are single-machine numbers, not a benchmark suite; your results will vary with hardware. Methods and more results are in [docs/RESULTS.md](docs/RESULTS.md).

## Build from source

Prerequisites: Windows 10/11 x64, [Rust](https://rustup.rs) (stable, MSVC toolchain), [Node.js](https://nodejs.org) 20+, WebView2 runtime.

```powershell
git clone https://github.com/KaZuN00B/Buster.git
cd Buster

# Rust crates and their tests
cargo test --workspace --release

# UI checks: types, filter-syntax tests, and the browser tests (headless Chrome, mock backend)
cd ui; npm ci; npm run typecheck; npm test; npm run build; npm run test:browser; cd ..

# UI dependencies and the desktop app + NSIS installer
cd ui; npm ci; cd ..
.\ui\node_modules\.bin\tauri build
```

The installer lands in `target\release\bundle\nsis\` and the portable binary is `target\release\buster.exe`.

Tips:

- On machines with little RAM or a small page file, limit parallelism with `set CARGO_BUILD_JOBS=2`. The release profile disables LTO for the same reason.
- Run the live index checks (need an elevated shell): `cargo run --release -p buster-ntfs --example scan -- C` and `cargo run --release -p buster-ntfs --example verify -- C`.
- UI development without the backend: `cd ui; npm run dev`, then open `http://localhost:3000/?mock` for a fake 200,000-file index.

### Repository layout

| Path | Purpose |
|---|---|
| `crates/buster-core` | Index, search, file kinds (pure Rust, platform independent) |
| `crates/buster-ntfs` | MFT scan, USN journal watcher, privilege detection, and the optional background service with its client and pipe protocol (Windows) |
| `crates/buster-walk` | Folder-walking indexer and change watcher for drives without an MFT (Windows) |
| `crates/buster-engine` | Scan orchestration, drive hot-plug, re-baselining, search sessions, search inside files, text preview |
| `crates/buster-thumb` | Shell thumbnails as PNG, the Windows context menu and drag-out of files (Windows) |
| `src-tauri` | Tauri v2 desktop app, IPC commands, `bthumb://` thumbnail protocol |
| `ui` | Next.js (static export) interface; `ui/browser` holds the browser tests (run in CI), `ui/realapp` the scripts that drive the real app |
| `docs` | User guide, architecture, measured results, testing, roadmap, original decision record |
| `brand` | Logo files |

## Status and roadmap

**Working today:** fast indexing of every drive (file table for NTFS, folder walk plus live watching for everything else, hot-plug), a saved index for instant starts, live updates, journal-reset recovery, a first-run setup wizard, search with typed filters, operators and regular expressions, opt-in search inside files with line numbers and a text preview, thumbnails and Explorer-style scaling, the quick search bar, saved and pinned searches and files, drag-out, your own actions, opt-in rename and delete, the duplicate finder with safe cleanup, the optional background service (no administrator rights for the window), a native menu bar, themes and a JSON settings file, a Windows installer and a portable build.

**Not done yet** (see [docs/ROADMAP.md](docs/ROADMAP.md)): letting the service keep the index live while no window is open, content search inside Office and PDF documents, OCR, natural-language queries, remote sources (S3, Tailscale), code signing, an update check.

**Known limitations:**
- The installer and binaries are unsigned, so Windows SmartScreen warns.
- The very first start scans every drive (about 4 to 6 s for 1.4M files); later starts load the saved index. Drives that are walked rather than read from a file table are walked again on every start.
- Search inside files reads the candidate files while you search (about 3 s warm and 7 s cold over 115,000 text files here); there is no content index, and Word, PDF and Excel files are not read.
- Drives other than fixed NTFS are walked rather than read from a file table, so very large ones index more slowly.
- Path-only searches are slower than name searches (about 170 ms at 1.4M files).
- The duplicate list shows the 2,000 largest groups.
- Office files show content previews only when Office's thumbnail handler is installed.

## Settings

Open **Tools > Settings** (Ctrl + ,). Options are saved immediately to `%APPDATA%\Buster\settings.json`; the file is plain JSON, safe to edit or back up, and invalid values are replaced by defaults on load. For a portable install, create an empty file named `portable.flag` next to `Buster.exe` and Buster keeps `settings.json` there instead.

| Setting | Values |
|---|---|
| `theme` | `system`, `light`, `dark` |
| `accent` | any `#rrggbb` color |
| `density` | `compact`, `comfortable`, `spacious` |
| `thumb` | 16 to 320 (40 and below is the details list) |
| `showPreview`, `columns`, `sort` | preview pane, visible columns, default sort |
| `hiddenFilters` | built-in filter buttons to hide, for example `["apps"]` |
| `customTypes` | your own types, for example `{ "name": "Ebooks", "extensions": ["epub", "mobi"] }` |
| `actions` | your own programs for the right-click menu: `{ "name": "Edit in VS Code", "program": "code", "args": "-g {path}:{line}" }` (placeholders `{path}` `{name}` `{dir}` `{line}`) |
| `general` | start with Windows, tray and shortcut behavior, remembered searches, `contentSearch` (search inside files) with `contentMaxMb` (largest file read, 1 to 64), `contentExts` (extra text extensions) and `contentNoise` (also search caches and packages), `nativeChanges` (rename and delete) |
| `sizeUnits`, `dateStyle`, `uiScale`, `doubleClick` | `binary` or `decimal` sizes; `full`, `short` or `relative` dates; window scale 80 to 200 (percent); `open` or `reveal` on double click |
| `indexing`, `drives` | what to index and leave out (`mode`, `include`, `exclude`, `skipSystem`, `skipAppData`, `skipDev`, `skipNames`), which drives are read |

## Security and privacy

- **Local only.** Buster has no telemetry and makes no network requests of its own. It only reads network drives that you turn on in Settings.
- **Administrator rights.** Reading the file table needs them; the optional background service (Settings, General) holds them instead of the window. Through it everyone who uses the PC can search every drive. Buster shows the names of all indexed files to whoever uses the app, including files that user cannot read, as other file-table search tools do.
- **Files.** Searching by name never reads file contents. Search inside files (off by default) reads text files while it runs and stores nothing; it and the preview skip cloud-only files. Rename, Delete and moving by drag are off until you allow them in Settings. Windows reads files to make thumbnails, and "Verify contents" in the duplicate finder reads the files you ask it to compare. The duplicate finder only moves files to the Recycle Bin, always keeps one copy and asks before it does anything.
- Please report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first; it covers the dev setup, the checks to run, and what makes a good bug report.

## Acknowledgements

Inspired by [Everything](https://www.voidtools.com/) by voidtools, which showed how fast file search on NTFS can be. Buster is an independent project and is not affiliated with or endorsed by voidtools. Built with [Rust](https://www.rust-lang.org/), [Tauri](https://tauri.app/), [Next.js](https://nextjs.org/), [`memchr`](https://github.com/BurntSushi/memchr), [`rayon`](https://github.com/rayon-rs/rayon), [`arc-swap`](https://github.com/vorner/arc-swap), [TanStack Virtual](https://tanstack.com/virtual), [Framer Motion](https://www.framer.com/motion/) and [Lucide](https://lucide.dev/).

## License

[MIT](LICENSE) © 2026 KaZuN00B
