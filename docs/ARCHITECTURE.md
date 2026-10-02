# Architecture

How Buster is built today. The reasoning behind the original choices, including alternatives that were rejected, is in [ADR-0001](ADR-0001-architecture.md); where the two disagree, this document describes the code.

## Overview

```mermaid
flowchart TB
  subgraph Sources
    MFT[(NTFS $MFT)] --> NTFS[buster-ntfs<br/>MFT scan + USN watcher]
    JRN[(USN journal)] --> NTFS
    FS[(folders on exFAT, FAT32,<br/>USB, network)] --> WALK[buster-walk<br/>parallel walk + ReadDirectoryChangesW]
  end
  NTFS --> ENG
  WALK --> ENG
  ENG[buster-engine<br/>drive plans, hot-plug, saved index, status, search sessions] --> CORE
  CORE[buster-core<br/>index, queries, duplicates] --> APP
  THUMB[buster-thumb<br/>shell thumbnails] --> APP
  APP[src-tauri<br/>IPC, menu, settings, thumbnails protocol] --> UI[ui<br/>Next.js static export]
```

The app is one Windows process (the Tauri shell with the engine inside) plus the WebView2 renderer. The engine reads volumes through `buster_ntfs::Source`: a `Volume` opened directly when the process may do that, otherwise the same operations (volume info, scan into a `RecordSink`, follow the journal) answered by the optional background service over the named pipe `\\.\pipe\BusterIndexer` (`service.rs` is the server and the Windows service wrapper, `remote.rs` the client, `wire.rs` the length-prefixed binary messages, `src-tauri/src/service.rs` installation through `sc.exe` and an elevated copy of the program). Whether the process can read volumes is decided by trying to open one, not by looking at the token (with UAC off every token of an administrator looks elevated). When the window cannot read volumes it shows the permission screen and the engine waits, re-checking every second, so installing the service continues the start without a restart.

## Crates

| Crate | Responsibility |
|---|---|
| `buster-core` | The index: record columns, name arenas, queries (text, path, type, size, date, hidden), live overlay, file kinds, extension catalog, duplicate detection, folder rules (`ScopeRules`), snapshot serialization. Platform independent; the only I/O is reading and writing a stream. |
| `buster-ntfs` | Raw-volume MFT parser and bulk scanner, USN journal reader, journal creation, privilege detection (`Volume`, `is_elevated`), and the optional background service: `service` (pipe server and Windows service wrapper), `remote` (client and `Source`), `wire` (messages). |
| `buster-walk` | `scan` (parallel breadth-first walk), `Tree::resync_dir` (diff a directory against the index), `watch` (change notifications), `drives` (what is plugged in). |
| `buster-engine` | Waits for first-run setup, loads and saves the index file, chooses a method per drive, runs scans and watchers (resuming NTFS volumes from their saved journal position), handles hot-plug and re-baselining, applies the folder rules, publishes status and drive lists, and implements search sessions (paging, sorting, filters). |
| `buster-thumb` | `IShellItemImageFactory` to PNG; the native folder picker and the user's standard folders; the Explorer context menu (`shellmenu`); drag-out of files (`dragout`). |
| `src-tauri` | Tauri commands and events, native menu, settings file, sign-in task, global shortcut, tray, thumbnail worker pool and `bthumb://` protocol, duplicate sessions and the Recycle Bin operation. |
| `ui` | React UI: virtualized list and grid, dialogs, setup wizard and the option panels it shares with Settings, settings provider, mock backend for browser-only development. |

## The index (`buster-core`)

- **Records as columns.** `file_id`, `parent`, `size`, `mtime`, `ctime`, `attrs`, name offset and length, volume and kind are separate arrays. Names live in two arenas with identical offsets: the original text and a case-folded copy, each name followed by NUL so a match can never span two records. Parents are record indexes, so full paths are rebuilt only for the rows being shown, and renaming a folder changes one record.
- **Search.** Substring queries run `memchr` (SIMD) over the folded arena in 64K-record chunks across threads, stopping as soon as a page is full. Prefix queries binary-search a sorted permutation. Path terms are checked per directory instead of per file (a directory's path is built once per query).
- **Name-order listing.** A query with no text terms is answered by walking the precomputed sorted-name permutation, so the start screen and type filters on an empty search are instant at any size.
- **Live updates.** `Index` publishes an immutable `Generation` (a base snapshot plus a small overlay of changed files and a bitset of superseded base records) through `arc_swap`. Readers never lock. A writer applies a batch, rebuilds only the small overlay, and publishes. When the overlay passes max(50,000 ids, 1% of the base) it is merged into a new base.
- **Whole-volume changes.** `replace_volume` and `rebase_builder` swap one drive, or the whole NTFS set, atomically while holding the writer lock, so concurrent journal batches wait instead of being lost.
- **Memory.** About 104 bytes per file (columns about 48, two name arenas about 50, sorted permutation 4, id hash about 6, kind 1, bitmaps).

## How each drive is indexed (`buster-engine`)

A plan is chosen per drive every two seconds from `buster_walk::drives()` and your settings:

| Drive | Plan |
|---|---|
| Fixed, NTFS | **MFT**: bulk read of `$MFT` with parallel reads and parsing, then a USN watcher per volume. A journal that is deleted or has wrapped is detected and the NTFS set is re-baselined. |
| Fixed, other file system | **Walk** |
| Removable | **Walk** if "removable drives" is on |
| Network (mapped) | **Walk** if "network drives" is on; more read threads, because latency dominates |
| Excluded by the user | Off |

A change in the set of fixed NTFS drives triggers a rescan of the NTFS part; walked drives stay in place. A walked drive's lifetime is: scan, insert into the index, watch, and remove its records when it disappears or is switched off.

### Why diffing directories

`ReadDirectoryChangesW` says *which path* changed but not reliably *what* happened (events coalesce, renames arrive as pairs, buffers overflow). Buster treats each event as a hint: the affected directory is listed again and compared with the in-memory tree, producing exact add, remove and update records, including whole removed or new subtrees. If the notification buffer overflows, the drive is walked again.

## Quick search bar

`quick.rs` owns a second window (`quick.html`, label `quick`): frameless, transparent, always on top, no taskbar button. It is created on first use and destroyed again after ten idle minutes, because a second web view costs about 100 MB; creating it takes about 0.2 s. It copies the main window's WebView2 browser arguments, because WebView2 refuses two windows with different options on one data folder. The page sizes the window to its card (`quick_resize`), so the transparent window never covers more than it draws, and the backend hides the window when it loses focus (after a 0.5 s grace for activation).

The bar has its own search session (`quick_search`, `quick_act`), so the main window's results, paging and thumbnails are untouched. A second start (`--quick`, `--query`) reaches the running copy through the single-instance hand-over; the pending text is stored in the backend and fetched by the page (`quick_take`), so it is not lost when the window did not exist yet.

### Best match

`Generation::rank` packs a sort key above every record id: the match class of the worst-matching search word (0 = the name without its extension is the word, 1 = it starts with it, 2 = it starts a word, 3 = it is inside a word), then 1 for files under system and cache folders (Windows, Program Files, ProgramData, AppData, `node_modules`, `.git` and similar), then the name length without extension, then the days since the last change (newer first). Sorting the numbers sorts the matches. `rank_top` answers the first page without ranking every match: names that start with the first word are exactly the class 0 and 1 matches and are found by binary search in the sorted-name permutation, so when at least `k` of them satisfy the whole query they are the top `k` (a randomized test compares it with the full ranking). Otherwise, and when someone scrolls past the first page, every match is ranked and ordered lazily like the size sort.

### Narrowing, probing and remembering

- `probe` counts what several variants of a search would find (`count_matches`, no session, no change to the current results); the UI asks it for "this search without X" when a search finds nothing and offers the variants that find something.
- `facets` runs the search once, then `Generation::facets` counts the parent folders, kinds and years of every match (a hash map per folder, the biggest eight get their full path) and returns them with the exact total: about 0.1 s for a million matches. The UI turns a click into a filter token in the search text, so there is no hidden state: what you see in the box is what runs.
- Saved and recent searches are plain strings in `settings.json` (`saved`, `history`): the menus are written out as filters (`fullQuery`) before they are kept, so one string is a whole search, and the quick bar and `--query` can run it too. `sanitize()` caps them (30 recent, 50 saved, 512 bytes each, no control characters) and forgets the history when "Remember my searches" is off.

### Typed filters

`ui/lib/tokens.ts` parses `key:value` words out of the search text (no imports, covered by Node tests) and the UI turns them into the structured filters the backend already has: kinds, extensions, size, modified and created ranges, and raw attribute bits (all of, any of, none of). The backend only adds quoting to the plain text (`"annual report"`). Keeping the syntax in the UI means the chips, the Type dropdown, the quick bar and `--query` share one parser, and the query engine stays a function of structured input.

## Saved index and startup

The index lives in memory, but the engine writes it to one file so a start does not have to read the disk again. The file (`%LOCALAPPDATA%\Buster\index.bin`, or next to the exe in portable mode) is laid out as:

```
BUSTERIX | format u32 | header length u64 | header JSON | snapshot | scope state | ENDBUSTR
```

The header holds the Buster version, a fingerprint of the folder rules, and for each drive its method, volume serial number and (for NTFS) the USN journal id and next USN. The snapshot is the columns, the two name arenas, the sorted-name permutation and the id hash, written as raw little-endian arrays and checked for consistency when read (a damaged file is "no cache", never a crash). The file is written to a temporary name, synced and renamed, so a crash or power loss leaves the previous copy.

Start sequence:

1. If setup is not finished, the engine reports `setup` and waits; the UI shows the wizard and `finish_setup` supplies the drive and folder choices.
2. Otherwise the engine loads the file. It is used only if the version and the rules fingerprint match. The cached index is published immediately and the status becomes `ready` with `fromCache: true` (0.12 s for 1.47 million files).
3. Each NTFS volume is *resumed*: if its serial number matches and its journal id is the same with the saved position still available (`Volume::can_resume`), the USN watcher starts from the saved position and replays what happened while Buster was closed. Any other NTFS volume is scanned from the MFT again and replaces only its own records.
4. Walked drives keep their cached records and are walked again in the background (which adds, updates and removes by diffing), because a folder walk has no journal to replay.

The journal position is read *before* the snapshot is taken, so the file is never older than its cursor: replaying a few changes twice is harmless, missing one is not. A saver thread writes the file after the first scan and then at most every five minutes while something changed; `Engine::shutdown` writes it once more when the program exits (about 0.8 s for 159 MB). While the journal is quiet the watcher still reports its position every 30 seconds so the saved cursor does not fall behind the journal's tail.

## Folder rules

`ScopeRules` (settings: indexing mode, folders to include, folders to exclude, skip lists) is applied in two places, so the index always means "what the rules allow":

- **Whole volumes.** After a scan, `Generation::scoped` produces a builder that keeps only allowed records, atomically with the replace or rebase (writers hold the lock). In "folders" mode ancestors of an included folder are kept so full paths still resolve; drives that contain no included folder are Off.
- **Live changes.** `ScopeState::filter_changes` decides for each USN or watcher change whether it is in scope. It keeps packed (volume, id) sets of excluded directories, included directories and kept ancestors, which are learned during scans and updated as directories are created, moved and removed, and are saved with the index so a resumed start filters correctly. Within one batch a directory reported before its parent is still classified correctly: the batch is processed repeatedly until nothing more can be learned.

Changing the rules changes the fingerprint, so the saved index is discarded and the engine scans again under the new rules.

## Search sessions

A search creates a `Session` holding the query, its filters and the ids found so far. The UI asks for pages by offset; the session extends itself on demand.

| Mode | When | Cost |
|---|---|---|
| Listing | No text terms, default or name order | Walks the sorted-name permutation |
| Scan | Text terms, default order | SIMD scan, stops when the page is full |
| Top-K | Sort by size or date | Collects all matches, then selects the top K lazily, exactly |
| Full sort | Text terms with name or path order | Collects up to 1M matches and sorts |
| Ranked | Sort: Best match | Ranks every match, ordered lazily |
| Content | A `content:` filter | Matches arrive in the order found while background threads read the files |

The exact total is computed on another thread and pushed to the UI as an event.

## UI and IPC

- Commands take typed arguments and validate them in Rust (query length and characters, extension lists, settings values). The UI never sends a file path: open, reveal, thumbnail and duplicate actions refer to a row of a backend session, and the backend looks the path up.
- Push events replace polling: `engine-status`, `search-count`, `index-changed` (coalesced to at most once per 1.5 s), `volumes-changed`, `settings-changed`, `paused`, `menu`.
- Selecting several rows is UI state; the backend gets positions of the current search and resolves paths itself (`copy_selection`, `export_results`). Files go to the clipboard as `CF_HDROP` (`buster-thumb::copy_files`), results as `CF_UNICODETEXT`, and the save dialog is a native `IFileSaveDialog`. Export is capped at 200,000 rows.
- **Pause** is a flag on the engine. The USN watcher and folder-watcher callbacks block while it is set (`Engine::hold`), so the journal and the watcher buffer keep the changes and nothing is lost; a long pause can overflow them, and then the normal re-baseline or re-walk path runs.
- `Engine::explain(path)` checks, in order: path shape, drive present, drive switched off, the folder rules (`ScopeRules::why_skipped`), the index (`Generation::find_path`), the disk. `Generation::folder_weights` counts files per folder subtree in one pass and drops folders that are almost entirely one subfolder. `Engine::activity` is a ring of the last 200 events.
- `crates/buster-thumb/src/shellmenu.rs` shows the Explorer menu: one long-lived STA thread owns a hidden window (owner-draw submenus send their messages there, and commands such as Properties need the invoking thread alive), binds an `IShellItemArray` to `IContextMenu` (`BHID_SFUIObject`), removes the verbs delete, cut, rename, paste and link unless `general.nativeChanges`, runs `TrackPopupMenuEx` at the cursor and calls `InvokeCommand`. The `shell_menu` command takes result positions, never paths.
- `crates/buster-engine/src/content.rs` is the opt-in "search inside files": no content index. `Session::new` runs the name, type, size and date part of the query, keeps files (no folders, 0 < size <= 2 MB, text kinds unless the query names a type, nothing under `Generation::without_noise_folders` unless the query contains a path) and hands them to a `ContentJob`, which reads them on a 4-thread rayon pool and lower-cases and memmem-searches each file (UTF-8 or BOM-marked UTF-16; a NUL in the first 4 KB means binary). The session is in `Mode::Content`: `sync()` appends matches in the order found, so row positions never change. The app polls the job every 250 ms and emits `content-progress`, then `search-count`; a replaced session cancels its job in `Drop`; `stop_content` cancels the current one. A trigram index would make it instant but costs disk, indexing time and upkeep; this is the part to revisit if reading proves too slow.
- `src-tauri/src/library.rs` keeps pinned paths and recently opened paths in `library.json` (written atomically, cleaned on load: drive-letter paths only, capped at 100 and 30). `pin_selection` takes paths from the backend search session like the copy commands; `library_open` and `library_unpin` take a position in the backend's own list. `open_item` and the quick bar's open call `library::note_opened`, which records only while "Remember my searches" is on.
- `src-tauri/src/changes.rs` is the opt-in rename and delete (`general.nativeChanges`, the same switch that unhides Delete and Rename in the Windows menu): paths come from the search session, a rename stays in the item's folder, rejects names Windows does not allow and never replaces an existing item, and a delete (at most 200 items) uses the duplicate finder's Recycle Bin call. `actions.rs` runs the user's own programs: the page names an action id and list positions, the backend splits the argument template first and fills `{path}`, `{name}`, `{dir}` and `{line}` into each argument afterwards (so a path with spaces stays one argument), once per file, at most ten files.
- `drag_out` hands the chosen rows to `buster-thumb::drag_files` on the main thread (OLE needs it): the shell's own data object (`BHID_DataObject`) and `DoDragDrop` with copy and link, and move only when changes are allowed. The page cancels the browser's own drag in `dragstart` and calls it.
- `preview_text` returns the first 64 KB of a text file (`buster-engine::read_preview`); folders, binary files and cloud placeholders (`NOT_LOCAL` attributes) return nothing. The same attribute check keeps search inside files from downloading cloud-only files.
- `src-tauri/src/service.rs` installs and removes the background service through `sc.exe` and an elevated copy of the program (`--service-install`, `--service-remove`); the service itself is `buster.exe --service`.
- Thumbnails are served by the custom `bthumb://` protocol into ordinary `<img>` tags. A pool of four worker threads handles requests newest first, drops requests whose search is gone, and keeps up to 160 MB of PNGs in an LRU cache.
- The Tauri capability set is minimal: events and app info. No filesystem, shell or HTTP plugin is exposed to the page.

## Duplicates

`Generation::duplicates` hashes (case-folded name, optionally size) for every live file outside skipped folders, sorts the pairs, and groups equal runs, then splits by exact comparison to be collision-proof. Hard links (same volume and file id) count once. Groups list copies newest first. Folder skipping uses memoized per-directory flags built from the parent chain.

Removal (`trash_duplicates`) works on a backend session and enforces: valid session, valid indexes, at least one live copy per group, size unchanged since the scan, no wildcard characters in the path, and `SHFileOperationW` with `FOF_ALLOWUNDO | FOF_WANTNUKEWARNING` so the Recycle Bin is used and Windows warns instead of silently deleting permanently.

## Settings and the setup wizard

`settings.rs` owns the JSON file (`%APPDATA%\Buster\settings.json`, or next to the exe in portable mode). Every value is validated by `sanitize()` on load and on save; the UI always receives the cleaned value back. Saves are atomic (write a temp file, then rename). A settings file from before the wizard existed has no `setupDone` key and counts as set up.

The wizard and the Settings tabs share one set of option panels (`ui/app/prefs.tsx`). The wizard edits a draft and applies it at the end (`finish_setup` on first run, a normal settings save when re-run); the Indexing tab edits a draft too, because applying folder rules rebuilds the index. Only one copy runs (`tauri-plugin-single-instance`); a second start shows the first window and exits, and a copy started by "Restart as administrator" waits for the old one to exit first (`--after-exit <pid>`) so it is not mistaken for a second copy. Windows-level options go through their own commands so a failure can be shown: `apply_autostart` creates or removes a scheduled task (`schtasks /Create /XML`, run level highest available, so the elevated app starts at sign-in without a UAC prompt) and `apply_hotkey` registers one of a fixed list of global shortcuts.

## Known design limits

- The saved index is a full rewrite (about 0.8 s for 159 MB); incremental saving is a next structural step, and the service does not yet hold the index while no window is open ([roadmap](ROADMAP.md)).
- Walked drives are re-walked on every start; they have no journal to replay.
- The worst-case substring scan is memory-bandwidth bound: p95 about 6 ms at 5M records and about 11.5 ms at 10M (synthetic names).
- Walked drives have synthetic file ids, so a rename of a file appears as remove plus add.
- The duplicate list is capped at the 2,000 largest groups.
