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
  ENG[buster-engine<br/>drive plans, hot-plug, status, search sessions] --> CORE
  CORE[buster-core<br/>index, queries, duplicates] --> APP
  THUMB[buster-thumb<br/>shell thumbnails] --> APP
  APP[src-tauri<br/>IPC, menu, settings, thumbnails protocol] --> UI[ui<br/>Next.js static export]
```

The app is one Windows process (the Tauri shell with the engine inside) plus the WebView2 renderer. Splitting the engine into an elevated background service is planned; the engine crate has no UI dependencies so it can move.

## Crates

| Crate | Responsibility |
|---|---|
| `buster-core` | The index: record columns, name arenas, queries (text, path, type, size, date), live overlay, file kinds, extension catalog, duplicate detection. Platform independent, no I/O. |
| `buster-ntfs` | Raw-volume MFT parser and bulk scanner, USN journal reader, journal creation, privilege detection (`Volume`, `is_elevated`). |
| `buster-walk` | `scan` (parallel breadth-first walk), `Tree::resync_dir` (diff a directory against the index), `watch` (change notifications), `drives` (what is plugged in). |
| `buster-engine` | Chooses a method per drive, runs scans and watchers, handles hot-plug and re-baselining, publishes status and drive lists, and implements search sessions (paging, sorting, filters). |
| `buster-thumb` | `IShellItemImageFactory` to PNG. |
| `src-tauri` | Tauri commands and events, native menu, settings file, thumbnail worker pool and `bthumb://` protocol, duplicate sessions and the Recycle Bin operation. |
| `ui` | React UI: virtualized list and grid, dialogs, settings provider, mock backend for browser-only development. |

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

## Search sessions

A search creates a `Session` holding the query, its filters and the ids found so far. The UI asks for pages by offset; the session extends itself on demand.

| Mode | When | Cost |
|---|---|---|
| Listing | No text terms, default or name order | Walks the sorted-name permutation |
| Scan | Text terms, default order | SIMD scan, stops when the page is full |
| Top-K | Sort by size or date | Collects all matches, then selects the top K lazily, exactly |
| Full sort | Text terms with name or path order | Collects up to 1M matches and sorts |

The exact total is computed on another thread and pushed to the UI as an event.

## UI and IPC

- Commands take typed arguments and validate them in Rust (query length and characters, extension lists, settings values). The UI never sends a file path: open, reveal, thumbnail and duplicate actions refer to a row of a backend session, and the backend looks the path up.
- Push events replace polling: `engine-status`, `search-count`, `index-changed` (coalesced to at most once per 1.5 s), `volumes-changed`, `settings-changed`, `menu`.
- Thumbnails are served by the custom `bthumb://` protocol into ordinary `<img>` tags. A pool of four worker threads handles requests newest first, drops requests whose search is gone, and keeps up to 160 MB of PNGs in an LRU cache.
- The Tauri capability set is minimal: events and app info. No filesystem, shell or HTTP plugin is exposed to the page.

## Duplicates

`Generation::duplicates` hashes (case-folded name, optionally size) for every live file outside skipped folders, sorts the pairs, and groups equal runs, then splits by exact comparison to be collision-proof. Hard links (same volume and file id) count once. Groups list copies newest first. Folder skipping uses memoized per-directory flags built from the parent chain.

Removal (`trash_duplicates`) works on a backend session and enforces: valid session, valid indexes, at least one live copy per group, size unchanged since the scan, no wildcard characters in the path, and `SHFileOperationW` with `FOF_ALLOWUNDO | FOF_WANTNUKEWARNING` so the Recycle Bin is used and Windows warns instead of silently deleting permanently.

## Settings

`settings.rs` owns the JSON file (`%APPDATA%\Buster\settings.json`, or next to the exe in portable mode). Every value is validated by `sanitize()` on load and on save; the UI always receives the cleaned value back. Saves are atomic (write a temp file, then rename).

## Known design limits

- The index is rebuilt on each start; the saved index and the service split are the next structural steps ([roadmap](ROADMAP.md)).
- The worst-case substring scan is memory-bandwidth bound: p95 about 6 ms at 5M records and about 11.5 ms at 10M (synthetic names).
- Walked drives have synthetic file ids, so a rename of a file appears as remove plus add.
- The duplicate list is capped at the 2,000 largest groups.
