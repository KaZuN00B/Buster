# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0] - 2026-10-01

The "make it yours, find and clean, every drive" release.

### Documentation
- User guide, architecture overview, measured results, testing guide and release checklist; README, security policy and contributing guide brought up to date.

### Changed
- The row of file-type buttons is now a single Type dropdown with tick boxes (built-in and your own types) plus removable tags for active filters. The toolbar wraps on narrow windows instead of scrolling sideways or overlapping.

### Added (Phase 3: every drive)
- Folder-walking indexer for exFAT, FAT32, ReFS, USB and SD drives and, optionally, mapped network drives, with a live change watcher (`ReadDirectoryChangesW`) that diffs each changed folder against what is indexed, so renames, moved folders and bursts are handled. Junctions and symlinks are listed but not followed.
- Drive hot-plug: drives that appear are indexed and drives that disappear are removed within a few seconds; a change in the set of fixed NTFS drives triggers a rescan.
- Settings > Drives: per-drive on/off switches with state and file counts, plus switches for removable and network drives (network is off by default). The status bar lists the indexed drives.
- File-table rescans no longer drop the records of walked drives.

### Added (Phase 2: find and clean)
- Duplicate finder (Tools > Find duplicates, Ctrl+D): groups by name and size or by name only, skips system, AppData and developer folders unless asked, marks the newest copy, ignores hard links, optional SHA-256 verification, and moves chosen older copies to the Recycle Bin. Safety rules enforced in the backend: paths never come from the UI, at least one copy per group always stays, files whose size changed since the scan are refused, and Windows warns before any permanent deletion.
- Size filter (over 1 MB / 10 MB / 100 MB / 1 GB, under 100 KB) and modified-date filter (today, 7 days, 30 days, last year, older than a year) that combine with text and type filters.
- Largest files view (Tools > Largest files); sorting by size or date now uses an exact top-K selection over the whole index instead of the first million matches.

### Added (Phase 1: make it yours)
- Native Windows menu bar (File, Edit, View, Tools, Help) with shortcuts.
- Settings window and JSON settings file (`%APPDATA%\Buster\settings.json`, portable mode via `portable.flag`): theme (system, light, dark), accent color, density, visible columns, default view, preview pane, default sort. Values are validated on save and on load.
- File-type catalog (Tools > File types): every extension in the index with file count and total size; select extensions to create named custom types that become filter buttons; one-click "Show" for any extension.
- Built-in filter buttons can be hidden in Settings.
- Help menu: documentation, issue reporting and update links (fixed list, opened in the default browser), keyboard shortcuts, About.
- Re-index now command.

## [0.1.1] - 2026-10-01

### Changed
- Buster now opens on the full list of files and folders (name order) instead of an empty search box. Term-less queries, with or without a type filter, are answered from the precomputed name order, so they are instant at any index size.

### Fixed
- The exact result total could be lost when a search finished faster than the UI registered its listener, leaving "N+ results" on screen.

## [0.1.0] - 2026-10-01

First public preview.

### Added
- NTFS master file table scan with parallel reads and parsing, including attribute lists, hard links and Win32/DOS name handling.
- USN change journal watcher with create, rename, delete and size updates, automatic journal creation, and re-baselining when the journal is reset or deleted.
- In-memory index (struct-of-arrays, name arena, SIMD substring search, sorted-name prefix search) with a lock-free overlay for live updates, about 104 bytes per file.
- Multi-term search with path terms (`users\ .png`; path-only queries use a per-directory precheck instead of rebuilding every path) and type filters: Photos, Videos, Audio, PDF, Word, Excel, PowerPoint, Text and code, Archives, Apps, Folders.
- Windows shell thumbnails for photos, videos and PDFs with icon fallback, served through a `bthumb://` protocol with a worker pool and LRU cache.
- Explorer-style scaling with Ctrl + mouse wheel, pinch, or Ctrl + plus / minus / zero; details list and thumbnail grid; preview pane; sorting.
- First-run indexing screen, administrator elevation screen with restart button, tray icon, light and dark themes.
- NSIS installer (per-machine, unsigned).

### Known limitations
- Binaries are unsigned (SmartScreen warning).
- The app embeds the indexer and must run elevated; no background service yet.
- The index is rebuilt on every launch (about 4 to 6 s for 1.4M files).
- Drives other than fixed NTFS are walked, not read from a file table, so very large ones index more slowly.

[Unreleased]: https://github.com/KaZuN00B/Buster/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/KaZuN00B/Buster/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/KaZuN00B/Buster/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/KaZuN00B/Buster/releases/tag/v0.1.0
