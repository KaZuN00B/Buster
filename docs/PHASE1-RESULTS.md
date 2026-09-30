# Buster Phase 1 checkpoint (2026-10-01)

Refers to ADR-0001 sections. Windows only (ADR 0.11). All numbers measured on: Windows 11 Pro, 12 logical CPUs (Intel Family 6 Model 151), 24 GB RAM, C: NTFS with 1.34M MFT records, release build.

## Built
| Crate / dir | Purpose |
|---|---|
| `crates/buster-core` | FileRecord, arena snapshot, SIMD substring + prefix search, id hash, overlay index with RCU (`arc_swap`), multi-term/path query (ADR 0.2, D3, D4) |
| `crates/buster-ntfs` | Raw-volume MFT scan (parallel reads + parse), USN journal watcher, journal creation, elevation detection (ADR 0.1, D1b) |
| `crates/buster-engine` | Scan orchestration, per-volume watchers, re-baseline on journal invalidation, search sessions, sorting |
| `src-tauri` | Tauri v2 app `buster.exe`: commands, push events, tray, Mica, relaunch-as-admin |
| `ui` | Next.js static export: first-run, elevation screen, virtualized results, tokens, motion tokens |
| `dist/` | `Buster.exe` (portable, needs admin) and `Buster_0.1.0_x64-setup.exe` (NSIS installer, unsigned) |

## Measured results
| Criterion | Result | Conditions |
|---|---|---|
| Initial full index | **4.0 s** scan + 0.2-0.4 s finish for 1,337,431 records (~3.0 s/M) | C:, warm; read-bound: 2.6 s waiting on disk, 0.5 s parse, 0.5 s push |
| Index memory | **103 B/record** real data (95 B synthetic); 138 MB at 1.34M | heap capacity sum; app process working set 171 MB after load |
| Filename query, real volume | 1.0-2.9 ms first page | 1.34M records, release, queries `windows`, `notepad.exe`, 100 rows |
| Synthetic worst-case substring, first page p95 | 5.78 ms at 5M, **11.53 ms at 10M** | no-match needle (full scan), 50 runs |
| Live update latency (USN) | create 33 ms, rename 30 ms, delete 34 ms, resize correct | example `scan`, temp dir on C: |
| MFT parser correctness | 3,506 / 3,506 sampled files exact size + existence | `scan` oracle vs `std::fs` |
| Full-tree oracle, scratch NTFS volume | 4,906 on disk, **0 missing**, includes 400 hard links with attribute lists, unicode names | VHDX volume, `verify` example |
| Full-tree oracle, C: | 1,310,940 on disk; 65 missing, 164 extra | live system changing during the walk; expected churn |
| Journal deleted | detected in ~1.7 s; engine `Ready > Rebaselining > Ready`, 3.7 s rescan | VHDX volume, `fsutil usn deletejournal` |
| Not elevated | `NeedsElevation` with clear message, no crash | limited-token run |
| Tests | 13 unit tests pass (8 core, 5 parser) | `cargo test --workspace --release` |

## Not yet met or not done
- ADR D1 service split is **not built**: the app embeds the engine and shows a "Restart as administrator" screen. `buster-indexd` is a later step.
- No persisted snapshot: every launch rescans (4-6 s on this machine).
- 10M-record worst-case substring misses 10 ms (11.5 ms), as predicted in ADR 0.3.
- Default result order is index (MFT) order, not name order. Column headers sort (sorting collects up to 1M matches first).
- Keystroke-to-paint latency with effects on: instrument exists (status bar shows p50/p95) first real-app samples: p50 19-82 ms, p95 32-565 ms depending on query (path-only queries and cold thumbnail loads are the slow cases). No controlled benchmark yet.
- Installer install/uninstall flow **not executed**. UI screens beyond search and first-run (settings, sources, topology map) not built. Phase 2 (content, NL query, OCR, remote) not started.
- NTFS only; ReFS/exFAT/network drives not indexed.

## Addendum: thumbnails, type filters, view scaling (2026-10-01)
- `crates/buster-thumb`: thumbnails from the Windows shell (IShellItemImageFactory, the provider Explorer uses), PNG-encoded; icon fallback; folders icon-only. `src-tauri/src/thumb.rs`: 4 workers, newest-first queue, stale-request drop, 160 MB LRU keyed by path+mtime+size. Served to the webview through the `bthumb://` protocol (path always resolved from the backend session, never from the URL).
- `buster-core::kind`: 1 byte/record file kind (photos, videos, audio, PDF, Word, Excel, PowerPoint, text/code, archives, apps, folders). Index is now ~104 B/record. Filters are a bitmask in the query, combinable with text.
- UI: filter chips (multi-select), details list + thumbnail grid, Ctrl+wheel / pinch / Ctrl +,-,0 scaling (16-320 px, list below 40 px), size slider, sort menu, preview pane, selection-preserving live refresh (journal events, throttled to 1.5 s).
- Verified in the real app over the WebView2 debug port (system files only): 18/18 wallpaper tiles loaded through `bthumb`, Ctrl+wheel 160 px to 323 px tiles, PDF thumbnails render, Office template files fall back to icons (they embed no thumbnail; real Office documents use the Office thumbnail handler when installed).
- Thumbnail latency (shell, this machine): JPEG ~110-210 ms first hit, PDF ~110 ms, MP4 ~2.8 s cold, folder previews ~0.8 s (so disabled).
