# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.6.2] - 2026-10-02

### Added
- **More settings.** Settings, View: the size of the text and buttons (80 to 200 %), file sizes in binary (KB) or decimal (kB) units, dates as date and time, date only or relative, and what a double click does (open, or show in Explorer). Settings, Indexing: "Never index these names" (folders or files such as `target`, `.venv`, `Thumbs.db`, anywhere). Settings, General, with Search inside files on: the largest file to read (1 to 64 MB, was fixed at 2 MB), more file extensions to read as text, and whether to search caches, packages and system folders too.

### Fixed
- Leaving out a whole drive, a whole user folder (`C:\Users\you`) or a folder that holds Documents, Downloads and so on now asks for confirmation. One click on "Leave out" in "What fills the index" could hide every personal file from every search.

## [0.6.1] - 2026-10-02

### Added
- **Text preview.** With the preview pane on, a text or code file shows its first 64 KB as text (UTF-8, or UTF-16 with a byte-order mark; files that look binary keep their icon). After a content search the searched words are marked and the first match is scrolled into view. Moving through the list quickly reads only the file where you stop.

### Changed
- A content hit now carries the line number of the first match and how often the text occurs in the file (shown when you hover the line). Custom actions get a `{line}` placeholder, so an action such as `code -g {path}:{line}` opens a hit at its line.
- The UI browser tests (rename and delete, actions, drag-out, preview, content highlight, operators, pinned files, hints and Settings size) live in `ui/browser` and run in CI on every push (`npm run test:browser`).

### Fixed
- Search inside files no longer reads files that are only in the cloud (OneDrive and similar placeholders): reading one would have downloaded it. The preview skips them too.
- The Settings dialog no longer shows a sliver of scrolled text above its tab row.

### Documentation
- New screenshots for every main screen (grid, PDFs, list, search inside files with the text preview, right-click menu, quick bar, duplicates, background service, drives, actions, setup, indexing), taken from generated demo data by scripts in `ui/realapp` and `ui/browser`. README, architecture, roadmap, contributing and user guide brought up to date.

## [0.6.0] - 2026-10-01

### Added
- **Background service: Buster without administrator rights.** Settings, General, Background service (or the permission screen) installs a Windows service, after one permission prompt, that reads the NTFS file table for the window. The window then runs as a normal user, indexes through the service, follows live changes through it, and recovers if the service stops and starts. Without the service nothing changes: Buster still asks to restart as administrator. The service is the same program started with `--service`, is removed in Settings or by the uninstaller, and is stopped and started around updates by the installer. Everyone who uses the PC can search every drive through it (see SECURITY.md).

## [0.5.0] - 2026-10-01

### Added
- The searched text is highlighted in the line shown for each content hit.
- **Drag files out of the results** into Explorer, a mail, a chat or any program that accepts files (list and thumbnail views). Dragging a chosen row takes all chosen rows; dragging another row takes just that one. Copy and link are always offered; move only when "Rename and delete files" is on. Items from different folders: only those in the first item's folder are dragged when Windows cannot combine them.
- **Rename and delete from results** (off by default; Settings, General, "Rename and delete files"). Right-click, Rename (F2) and Delete (Ctrl+Delete, to the Recycle Bin after a confirmation, up to 200 items). Rename keeps the folder and never replaces an existing item. The old "Delete and rename in the Windows menu" switch is this same setting.

### Fixed
- The search hints (recent searches, examples) no longer open by themselves when the window starts or gets focus; they open when you click the box or type.
- The Settings dialog has the same size on every tab, with the tab row staying in view while a tab scrolls.

## [0.4.0] - 2026-10-01

### Added
- **Quick search bar.** The global shortcut (or the tray menu, Tools > Quick search bar, `Buster.exe --quick`, `Buster.exe --query "text"`) opens a small frameless search box above any program: best matches first, at most eight rows, Enter opens, Ctrl+Enter shows in Explorer, Shift+Enter copies the path, Alt+Enter continues in the main window, Esc or a click elsewhere closes it. It has its own search session, closes its window after ten idle minutes, and opens in about 0.2 s the first time. Settings > General > Shortcut opens chooses between the bar (default) and the main window.
- **Typed filters.** `kind:` `ext:` `size:` `modified:` `created:` `in:` `is:` in the search box become removable chips and combine with the Type, size and date menus; completions appear as you type (Tab takes the first), an empty box offers examples, and a filter Buster cannot read is shown with the reason. The same box syntax works in the quick bar.
- **Quotes** keep a phrase together (`"annual report"`), also for `in:"my docs"`.
- **Sort: Best match** (main window and the quick bar): exact names, then names starting with your words, then word starts, then the rest; files outside system and cache folders first, shorter names, newer files. A shortcut answers the first page without ranking every match.
- Created-date and file-attribute filters in the backend (hidden, system, read-only, compressed, encrypted, link, cloud-only).

- **When nothing matches**, Buster counts what relaxed versions of the search would find (without a word, without a filter, including hidden files) and offers them, and says what the index leaves out on purpose with a link to change it. The status bar says **leaving out ...** with the same link.
- **Narrow** button (folders, types and years of the current results with counts; a click adds a filter), computed in about 0.1 s for a million matches.
- **Saved and recent searches**: the star in the search box, a list when the box is empty (also in the quick bar), Alt + Up/Down, and Settings > General > Remember my searches. A search is stored as one text with its filters written out.

- **Choosing several results.** Ctrl+click adds or removes a row, Shift+click or Shift+Arrow chooses a range, and a bar shows the count with **Copy files** (paste them into Explorer, mail or chat), **Copy paths** and **Copy names**. The right-click menu offers the same, plus Open and Show in Explorer for one row.
- **Export.** The Export button copies or saves every result (up to 200,000) as paths or as a CSV file (name, path, size, modified in UTC, type) that opens in Excel.
- **Why isn't a file found?** (Tools menu.) Paste a path and Buster says whether it is in the index, left out by one of your folder rules (and which), missing from the disk, on a drive that is not connected or still being scanned, or waiting because updates are paused.
- **Activity log** (Tools menu): the latest scans, saves, drive changes and rule changes with their times.
- **Pause live updates** (Tools menu, tray menu, or the status bar chip). While paused Buster stops reading changes; nothing is lost, they are read in when you resume.
- **Search operators.** `!word` leaves a word out (`!\folder\` a folder), `a|b` accepts either, `*` and `?` make a pattern for the whole name (`*.pdf`, `report*`), and `regex:...` matches a regular expression (linear time, ignores case; a broken one is explained instead of searched). They combine with each other, the typed filters and the quick bar, and `regex:` is completed as you type.
- **Pinned and recent files** (Tools menu). Pin results from the right-click menu or the selection bar; the last 30 files opened from Buster (main window or quick bar) are listed too. Open, show in Explorer, unpin or clear from one dialog. Recent files follow "Remember my searches" and are erased when it is turned off. Stored in `library.json` beside the settings; the page only ever names a list position, never a path.
- **Quick bar shows pinned and recent files** while its box is empty (up to five of each, only those still on disk). Arrows choose, Enter opens, Ctrl+Enter shows in Explorer.
- **Windows menu.** Right-click, Windows menu… (or Shift+F10, or the Menu key) shows Explorer's own context menu for the chosen results: Open with, Send to, Properties and the entries installed programs add. Delete, Cut, Rename and Create shortcut are hidden unless Settings, General, "Delete and rename in the Windows menu" is on.
- **Search inside files** (off by default; Settings, General). `content:word` or `content:"a phrase"` reads the candidate files from the disk while the search runs, a few threads at a time: results appear as they are found, the status bar shows progress with a Stop button, and nothing is stored. The rest of the query decides which files are read; by default text and code files up to 2 MB (UTF-8 and UTF-16), any type when the query names one, binary files always skipped, and package, cache and system folders left out unless the search names a folder. Each hit shows the line where the text was found, after the name (hover for the whole line). The quick bar hands such searches to the main window.
- **Custom actions** (Settings, Actions). A name, a program and arguments with `{path}`, `{name}` and `{dir}`; each action appears in the right-click menu and starts the program once per chosen file (up to 10), in the file's folder. Paths come from the search session, never from the page.
- **What fills the index** (Settings > Indexing): the folders that hold the most files, each with a one-click **Leave out**.

### Fixed
- With an empty search and "hide hidden files" on, the exact result total still counted hidden files.

## Also in 0.4.0 (developed as 0.3.0, never released separately)

The "set it up once" release: Buster no longer re-indexes on every start, and it asks how you want it set up.

### Added
- **Saved index.** Buster saves its index when it closes (and every few minutes while it runs) and loads it on the next start, so results are there in about 0.1 s instead of after a rescan: 1.47 million files start in 0.12 s from the saved copy against 4.6 s from scratch. NTFS drives then catch up from the saved USN journal position, so only what changed while Buster was closed is read. A drive whose journal was reset or whose volume serial changed, and walked (non-NTFS) drives, are read again; a saved index from another Buster version, made with other folder rules or damaged is ignored and rebuilt. The file is `%LOCALAPPDATA%\Buster\index.bin` (next to `Buster.exe` in portable mode).
- **First-run setup wizard** (Welcome, What to index, Drives, Look and feel, Behavior, Review). Nothing is scanned until you finish or skip it. Run it again from Tools > Setup wizard or Settings > Data.
- **Folder rules.** Index everything or only chosen folders; never index chosen folders; skip Windows and program files, AppData, or developer folders (`node_modules`, `.git`, `__pycache__`, `.cache`). The rules apply to scans and to live changes. Changing them in Settings > Indexing asks for "Apply and re-index".
- **Settings > Indexing and Settings > General.** Start with Windows (a scheduled task with the rights the index needs, so no prompt at sign-in), start in the tray, keep running in the tray when the window is closed, a global shortcut to open Buster (five presets), and show or hide hidden and system files.
- Native "choose a folder" dialog and one-click buttons for Documents, Desktop, Downloads, Pictures, Music and Videos.
- The uninstaller removes the sign-in task.
- Only one Buster runs at a time: starting it again (Start menu, shortcut, double click) brings the running copy to the front instead of opening a second index. "Restart as administrator" hands over cleanly, and the global shortcut lifts the window above other programs.

### Changed
- The first-run progress screen says the scan happens once.
- Settings files from before the wizard count as already set up, so upgrading does not show the wizard. The first start after upgrading builds the saved index once.
- "Reset to defaults" keeps your folder rules, drives, file types and behavior options.
- Dialogs taller than the window now scroll inside the dialog.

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

[Unreleased]: https://github.com/KaZuN00B/Buster/compare/v0.6.2...HEAD
[0.6.2]: https://github.com/KaZuN00B/Buster/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/KaZuN00B/Buster/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/KaZuN00B/Buster/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/KaZuN00B/Buster/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/KaZuN00B/Buster/compare/v0.2.0...v0.4.0
[0.2.0]: https://github.com/KaZuN00B/Buster/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/KaZuN00B/Buster/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/KaZuN00B/Buster/releases/tag/v0.1.0
