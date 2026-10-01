# Measured results

Everything here was measured, not estimated. Test machine: Windows 11 Pro, 12 logical CPUs (Intel Family 6 Model 151), 24 GB RAM, `C:` NTFS with about 1.4 million MFT records, release builds. Single machine, warm caches unless stated; treat these as indications, not a benchmark suite.

## Index and search

| Criterion | Result | Conditions |
|---|---|---|
| Full MFT scan | **about 4 s** for 1.34M records (about 3 s per million) | `C:`; read-bound: 2.6 s waiting for the disk, 0.5 s parsing, 0.5 s inserting |
| Start from the saved index | **0.12 s** until results are shown, against 4.64 s without it | `C:`, 1.47M records, release build, saved copy from the previous run (`cargo run --release -p buster-engine --example restart`) |
| Save on exit | 0.78 s; file 159 MB | Same index |
| Folder rules | 1.47M records without rules, 1.19M with `node_modules` skipped; the saved index of the old rules was discarded | Same machine |
| Index memory | **about 104 B per file**; 138 MB at 1.34M files | Heap capacity of all columns and arenas |
| Filename query, real volume | **1 to 3 ms** first page | 1.34M records, queries `windows`, `notepad.exe`, 100 rows |
| Start screen (everything, name order) | **0.3 to 4 ms** first page | 1.47M records |
| Best match, first 8 results (quick bar) | `notepad` 5 ms, `report` 5 ms, `doc` 4.5 ms, `windows` 10 ms; one letter (`e`: 1.0M matches, `a`: 0.86M) 26 and 37 ms | 1.47M records, real app. Ranking every match took 217 and 178 ms for the one-letter queries before the first-word shortcut |
| Narrow bar (facets of the results) | 107 ms for 1.01M matches (`e`), eight biggest folders with full paths | 1.47M records, real app |
| Quick bar, shortcut to visible window | 0.14 to 0.35 s the first time (creates the window), 30 to 75 ms afterwards | Real app, key press injected by a script |
| Quick bar memory | about 100 to 110 MB of web view memory while its window exists; closed after ten idle minutes, back in 0.15 to 0.2 s | Real app |
| Worst-case substring, first page, p95 | 5.8 ms at 5M, **11.5 ms at 10M** | Synthetic names, no match so the whole index is scanned, 12 threads |
| Path-only query (`folder\`) | about 170 ms to count all matches; first page with a name word about 25 ms | 1.4M records; builds each directory path once |
| Exact top-100 by size | **80 ms** | 1.47M files, whole index, then page 2 continues in order |
| File change visible in results (NTFS) | about 30 ms | Create, rename, delete and resize via the USN journal |
| Journal deleted | detected in about 1.7 s; rescan 3.7 s | Scratch NTFS volume, `fsutil usn deletejournal` |

## Correctness

| Check | Result |
|---|---|
| MFT scan vs file system, sampled | 3,506 of 3,506 files had the correct size and existed |
| MFT scan vs full directory walk, scratch NTFS volume (4,906 items incl. 400 hard links and Unicode names) | 0 missing |
| Same on live `C:` (1.31M items) | 65 missing, 164 extra: files changing during the walk |
| Walker vs directory walk (unit test) | identical sets after scan and after adds, removes, renames, kind changes and a vanished directory |

## Duplicates

| Check | Result |
|---|---|
| Scan of the whole index (name + size) | 343 ms total, 165 ms engine; 20,580 groups, 67,448 files, 13.3 GB reclaimable |
| Including system and developer folders | 137,082 groups in 885 ms |
| Safety rules (real app, scratch files) | Newest-first order correct; removing every copy refused; stale session, invalid index and changed-since-scan refused; the oldest copy moved to the Recycle Bin and the others stayed; repeating the request was a no-op |
| Content verification | Three identical 1 MB files reported identical (SHA-256) |

## Other drives

| Check | Result |
|---|---|
| Folder walk speed | about 120,000 records per second warm with 8 threads (`C:\Windows`, 129k records in 1.05 s); 95,000 per second on `C:\Program Files` |
| exFAT and FAT32 virtual disks (about 1,650 and 240 entries) | Counts matched the disk; searches returned the right drive letters; live create, delete, rename and folder rename visible in about 0.5 s |
| Unplug (detach) a FAT32 drive | Gone from the index and the drive list in about 3.4 s including the `diskpart` call |
| Plug it back in | Indexed and searchable in about 3.9 s including the `diskpart` call |
| Switch a drive off and on in Settings | Removed in about 2.4 s; back in about 1.6 s |
| Mapped network drive (local SMB loopback share) | Indexed when switched on; a file created over SMB appeared; disconnecting the share removed it in about 2.3 s |

Not measured: very large external drives, slow USB media, a physical removable drive (the virtual disks Windows reports as fixed), a real remote server over a slow link.

## Thumbnails

| Item | Time |
|---|---|
| JPEG, first request | about 110 to 210 ms |
| PDF (with a PDF thumbnail handler installed) | about 110 ms |
| MP4, cold | about 2.8 s |
| Folder previews | about 0.8 s, so folders always show an icon |

Windows' thumbnail providers are used, so results depend on what is installed.

## Interface

First samples from the status bar in the real app: keystroke to painted results p50 19 to 82 ms, p95 32 to 565 ms depending on the query. Path-only queries and cold thumbnail loads are the slow cases. There is no controlled UI benchmark yet.

## Known gaps

- The saved index is rewritten in full each time (about 0.8 s); incremental saving and a background service are planned.
- The duplicate list shows the 2,000 largest groups.
- Only synthetic data was used above 1.5M records.
- The installer's install and uninstall flows were checked by building and launching the packaged executables, not by a full clean-machine install test.
