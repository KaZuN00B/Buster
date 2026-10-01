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

> **Status: early preview (v0.1.0).** It works and is fast, but it is young software. See [what is and is not done](#status-and-roadmap) before relying on it.

## Features

- **Every drive.** Fixed NTFS drives are read straight from the file table. Everything else (exFAT, FAT32, ReFS, USB sticks, SD cards, optionally mapped network drives) is walked folder by folder and then watched for changes. Drives appear when plugged in and disappear when removed; Settings > Drives lets you switch any drive off.
- **Instant results.** Buster builds its index by parsing the NTFS master file table (MFT) and stays current by reading the USN change journal. Searching 1.4 million files takes 1 to 3 ms on the development machine.
- **Live.** Creating, renaming or deleting a file shows up in results in about 30 ms. If the journal is reset, Buster detects it and re-indexes instead of going stale.
- **Thumbnails.** Photos, videos and PDFs get real previews from the same Windows providers Explorer uses, with file-type icons as a fallback.
- **Explorer-style scaling.** Ctrl + mouse wheel (or trackpad pinch) resizes thumbnails from 16 to 320 px. Below 40 px the view becomes a details list.
- **Type filters.** A Type dropdown with tick boxes for Photos, Videos, Audio, PDF, Word, Excel, PowerPoint, Text and code, Archives, Apps, Folders and your own types; selected filters show as removable tags. Combine them with search text.
- **Search syntax.** Separate words must all match the file name. A word containing `\` matches against the full path, for example `users\ .png`.
- **Duplicate finder.** Tools > Find duplicates groups files with the same name and size (or the same name, to find versions) straight from the index in about 0.3 s for 1.4M files, marks the newest copy, and lets you move the older ones to the Recycle Bin. "Verify contents" reads the copies and compares SHA-256 hashes. Nothing is deleted without confirmation, one copy always stays, and Windows asks first if a drive has no Recycle Bin.
- **Size and date filters, largest files.** Filter by size (over 1 MB to over 1 GB, under 100 KB) and modified date (today to older than a year), and sort the whole index by size or date: the largest 100 of 1.4M files appear in about 80 ms.
- **Your own file types.** Browse every extension in your index with file counts and total size (Tools > File types), tick several to create a named type, and use it as a filter button. Hide built-in buttons you never use.
- **Native menu bar and settings.** File, Edit, View, Tools and Help menus with shortcuts, plus a Settings window: light, dark or system theme, accent color, row density, visible columns, default view and sort.
- **Settings you can see.** Saved as plain JSON in `%APPDATA%\Buster\settings.json` (or next to `Buster.exe` in portable mode).
- **Preview pane, sorting, open / show in folder / copy path**, tray icon.
- **Private by design.** Everything runs locally. Buster makes no network requests and sends no telemetry.

## Screenshots

| PDF thumbnails | Details list |
|---|---|
| ![PDF filter with thumbnails](docs/screenshots/pdf.png) | ![Details list view](docs/screenshots/list.png) |

| Duplicate finder | Settings |
|---|---|
| ![Duplicate finder](docs/screenshots/duplicates.png) | ![Settings and drives](docs/screenshots/drives.png) |

The screenshots use generated sample files and demo data, not real user data.

## Install

1. Download `Buster_x.y.z_x64-setup.exe` from the [latest release](https://github.com/KaZuN00B/Buster/releases/latest) and run it.
2. The installer is **not code-signed yet**, so Windows SmartScreen will warn you: choose *More info*, then *Run anyway*. You can verify the download against the SHA-256 checksum published with each release.
3. Start Buster. It needs administrator rights to read the MFT; if you start it normally it shows a screen with a **Restart as administrator** button.

**Requirements:** Windows 10 or 11 (x64), Microsoft Edge WebView2 runtime (preinstalled on Windows 11; the installer fetches it if missing).

## Usage

| Do this | To get this |
|---|---|
| Start Buster | Lists every file and folder on your drives in name order; filters and sorting apply to the list |
| Type in the search box | Results update on every keystroke |
| `report pdf` | Files whose names contain both `report` and `pdf` |
| `users\ .png` | PNG files whose path contains `users\` |
| Click a filter chip | Restrict to a file type (chips combine) |
| Ctrl + scroll over results | Scale thumbnails, or switch to the details list |
| Enter / double-click | Open the file |
| Ctrl + Enter | Show the file in Explorer |
| Esc | Clear the search (back to the full list) |
| Ctrl + D | Find duplicates |
| Ctrl + T | Browse all file types |
| Ctrl + , | Settings |
| Ctrl + P | Preview pane |

## How it works

```mermaid
flowchart LR
  MFT[(NTFS MFT)] -->|raw volume read| NTFS[buster-ntfs<br/>parse + USN watcher]
  USN[(USN journal)] --> NTFS
  NTFS --> ENG[buster-engine<br/>scan, watch, sessions]
  WALK[buster-walk<br/>folder walk + change watcher<br/>exFAT, FAT32, USB, network] --> ENG
  ENG --> CORE[buster-core<br/>arena index + SIMD scan<br/>RCU overlay]
  CORE --> APP[Tauri app<br/>IPC + events]
  THUMB[buster-thumb<br/>shell thumbnails] --> APP
  APP --> UI[Next.js UI<br/>virtualized list and grid]
```

- **Index.** A struct-of-arrays snapshot: file names live in one contiguous arena (original and case-folded), records are columns, parents are indexes, and full paths are rebuilt only for visible rows. About 104 bytes per file.
- **Search.** Substring queries use SIMD (`memchr`) over the folded arena, split across threads; prefix queries binary-search a sorted permutation.
- **Updates.** An immutable base plus a small overlay is published with a lock-free pointer swap (`arc_swap`), so searches never wait for writers. The overlay is merged into a fresh base when it grows.
- **Design record.** The reasoning and trade-offs are written up in [docs/ADR-0001-architecture.md](docs/ADR-0001-architecture.md); measurements are in [docs/PHASE1-RESULTS.md](docs/PHASE1-RESULTS.md).

### Measured on the development machine

Windows 11, 12 logical CPUs, 24 GB RAM, C: with 1.34 million MFT records, release build.

| Measurement | Result |
|---|---|
| Full MFT scan (limited by disk reads) | about 4 s |
| Index memory | about 104 bytes per file (138 MB for 1.34M files) |
| Filename query, first page of 100 | 1 to 3 ms |
| Path-only query such as `busterdemo\` (no name word to scan for) | about 170 ms to count every match; a first page that also has a name word is about 25 ms |
| Worst-case substring scan, synthetic 5M / 10M files | 5.8 ms / 11.5 ms (p95) |
| File change visible in results | about 30 ms |
| MFT parser vs. a directory walk (scratch volume, 4,906 items incl. hard links) | 0 missing |

These are single-machine numbers, not a benchmark suite. Your results will vary with hardware.

## Build from source

Prerequisites: Windows 10/11 x64, [Rust](https://rustup.rs) (stable, MSVC toolchain), [Node.js](https://nodejs.org) 20+, WebView2 runtime.

```powershell
git clone https://github.com/KaZuN00B/Buster.git
cd Buster

# Rust crates and their tests
cargo test --workspace --release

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
| `crates/buster-ntfs` | MFT scan, USN journal watcher, privilege detection (Windows) |
| `crates/buster-walk` | Folder-walking indexer and change watcher for drives without an MFT (Windows) |
| `crates/buster-engine` | Scan orchestration, drive hot-plug, re-baselining, search sessions |
| `crates/buster-thumb` | Shell thumbnails as PNG (Windows) |
| `src-tauri` | Tauri v2 desktop app, IPC commands, `bthumb://` thumbnail protocol |
| `ui` | Next.js (static export) interface |
| `docs` | Architecture decision record, results, roadmap |
| `brand` | Logo files |

## Status and roadmap

Working today: MFT scan, live USN updates, journal-reset recovery, search, thumbnails, filters, scaling, preview pane, installer.

Not done yet (see [docs/ROADMAP.md](docs/ROADMAP.md)): a background service so the UI does not need elevation, a saved index for instant startup, name-ordered default results, content search, OCR, natural-language queries, and remote sources (S3, Tailscale). Drives other than fixed NTFS are walked rather than read from a file table, so very large ones index more slowly.

Known limitations: the installer and binaries are unsigned; default result order is index order (click a column header or use the sort menu); path-only searches are slower than name searches (the per-directory path cache is planned); Office files show content previews only when Office's thumbnail handler is installed.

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

## Security and privacy

Buster needs administrator rights to open the raw volume. It shows the names of all indexed files to whoever is using the app, including files that user cannot read (as other MFT-based search tools do). It does not read file contents, open network connections or collect data. Please report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first; it covers the dev setup, the checks to run, and what makes a good bug report.

## Acknowledgements

Inspired by [Everything](https://www.voidtools.com/) by voidtools, which showed how fast file search on NTFS can be. Buster is an independent project and is not affiliated with or endorsed by voidtools. Built with [Rust](https://www.rust-lang.org/), [Tauri](https://tauri.app/), [Next.js](https://nextjs.org/), [`memchr`](https://github.com/BurntSushi/memchr), [`rayon`](https://github.com/rayon-rs/rayon), [`arc-swap`](https://github.com/vorner/arc-swap), [TanStack Virtual](https://tanstack.com/virtual), [Framer Motion](https://www.framer.com/motion/) and [Lucide](https://lucide.dev/).

## License

[MIT](LICENSE) © 2026 KaZuN00B
