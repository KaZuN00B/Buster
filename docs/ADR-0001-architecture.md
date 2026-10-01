# Buster — ADR-0001: Architecture Decisions and Feasibility Checkpoint (Phase 0)

See [ARCHITECTURE.md](ARCHITECTURE.md) for how the code works today; this record keeps the original reasoning.

Status: **ACCEPTED** (2026-10-01). Section 0.11 records the maintainer's decisions and supersedes conflicting text above. macOS material is kept for history only: the project is Windows-only.
Date: 2026-10-01. Later phases cite decisions as "ADR §x.y".
All numbers marked **[target]** are design targets, not measurements. Phase 1-4 must replace each with a measured value.

## 0.0 Dev environment facts (probed 2026-10-01)

| Item | Finding | Consequence |
|---|---|---|
| OS / RAM | Windows 11 Pro, 24 GB | Fine for 5M-record benchmarks |
| C: | NTFS 3.1, shell is elevated | MFT/USN work can be developed and tested here |
| rustc / cargo | 1.98.1 | OK |
| node / npm | 24.18 / 11.16; no pnpm | Use npm, or install pnpm |
| cargo-tauri | not installed | Install `tauri-cli` v2 in Phase 1 setup |
| tesseract | not installed | See §0.6, native OS OCR preferred |
| NSIS / WiX | not installed | Tauri bundler downloads them itself |
| macOS | **No Mac available** | macOS backend cannot be verified here (see §0.8, R1) |
| Prior-project code (OCR, job queue, extraction) | Not available | Rebuilt from scratch |

## 0.1 Low-level file system access

### Windows
- **Privilege.** Opening `\\.\C:` for MFT reads and `FSCTL_*_USN_JOURNAL` needs Administrator. A non-elevated process cannot get this silently.
- **Decision D1 — split process model.** An installer-registered Windows service `buster-indexd` (LocalSystem, auto-start) owns MFT/USN access and the index. The UI (Tauri app) runs **unelevated** and talks to the service over a named pipe whose ACL allows only the interactive user. One UAC prompt happens at install time, none at each launch.
  - Fallback if the service is not installed or not running: the app shows a first-run screen explaining why elevation is needed, offers "Install Buster service (UAC)" or "Run elevated this session", and falls back to slow directory walk (`FindFirstFileEx` large-fetch, parallel) with an explicit "degraded mode" banner. It never fails silently.
  - **Security consequence (accepted knowingly):** a SYSTEM-level indexer sees every filename, including files the current user cannot read. The service must filter results by the requesting user's access (cheap check on parent-directory ACL, cached) or expose an explicit setting. Everything has the same issue. Decision needed, see Q3.
- **Initial index:** parse `$MFT` directly. Read the `$MFT` data-run list, then stream the `$MFT` in large sequential chunks (1–4 MB), apply update-sequence fixups, parse records in parallel.
- **Incremental:** USN change journal (`FSCTL_QUERY_USN_JOURNAL`, `FSCTL_READ_USN_JOURNAL`), USN_RECORD_V2/V3, reasons create/delete/rename-old/rename-new/data-change/close. Persist `(JournalID, NextUsn)` with the index snapshot. No `ReadDirectoryChangesW`.
- **Journal invalidation (Phase 4 criterion):** re-baseline when `JournalID` differs, when saved `NextUsn < FirstUsn`, on `ERROR_JOURNAL_ENTRY_DELETED`, `ERROR_JOURNAL_NOT_ACTIVE`, `ERROR_JOURNAL_DELETE_IN_PROGRESS`, or on a volume-GUID change. UI shows "re-indexing volume X", never silently stale.
- **Crate split — `ntfs` crate (ColinFinck) vs custom:**

| Concern | `ntfs` crate | Custom |
|---|---|---|
| Read-only NTFS structures, `Read+Seek` over a volume | yes | |
| `$MFT` run-list decode (bootstrap), resident/non-resident attrs | yes | |
| Attribute list (`$ATTRIBUTE_LIST`) resolution | yes (per-file API) | hot-path version for base+extension records |
| Bulk sequential scan of all records | **no** — API is per-file-record, allocation-heavy, seeks | **custom scanner** (chunked read, fixups, zero-copy parse of only `$STANDARD_INFORMATION`, `$FILE_NAME`, `$DATA` size) |
| File-name namespace resolution | exposes namespace | custom rule: prefer Win32 / Win32+DOS, drop DOS-only (8.3) names; keep every hard-link name |
| Parent-ref to path reconstruction | | custom (parent index column, cycle guard, orphan handling) |
| USN journal | out of scope | custom (`windows` crate) |

  Decision D1b: custom hot-path parser (~600–900 LOC), using `ntfs` only as a **test oracle** (cross-check sampled records) and for bootstrap. Fallback path: `FSCTL_ENUM_USN_DATA` (no MFT parsing, gives name/parent/attrs but **no size or timestamps**).
- **Known MFT-parse hazards:** `$FILE_NAME` size/timestamps are stale (real size lives in `$DATA`, possibly in an extension record); records in use but orphaned; parent sequence-number mismatch; compressed/sparse/`$DATA` named streams; `\\?\` long paths; reparse points/junctions (do not follow); BitLocker volumes (raw read works only while unlocked); ReFS/FAT/exFAT volumes have no MFT (use directory-walk fallback).

### macOS
- APFS has no MFT. FSEvents is a change stream, not a bulk enumerator.
- **Decision D2 — bootstrap by parallel traversal using `getattrlistbulk`** (batched, several times faster than `readdir`+`stat`), not Spotlight. Spotlight tradeoff: fast, but dependent on Spotlight being enabled, excludes some paths, has its own privacy exclusions and lags. Traversal is self-contained and gives identical semantics to the Windows index.
- **Privilege analogue:** Full Disk Access (TCC). Detect by probing a protected path, show a clear screen with deep link to System Settings > Privacy > Full Disk Access.
- **Incremental:** FSEvents via `fsevent-sys`/`notify` backend, persist the last `FSEventStreamEventId` for replay across restarts (closest analogue to a USN cursor). Handle `MustScanSubDirs`, `UserDropped`, `KernelDropped`, `RootChanged`, `HistoryDone` by rescanning the affected subtree. Event coalescing means renames need stat verification.

### Common record
```
FileRecord { file_id: u64 (NTFS FRN / APFS inode), volume: u8, parent: u32 (index),
             name (arena ref), size: u64, mtime: u64, ctime: u64, attrs: u32 }
```
Full path is reconstructed from the parent chain for **visible rows only**, not stored. Remote records add `source_id` (see §0.7).

## 0.2 In-memory index structure

**Decision D3 — no radix trie as primary structure (deviation from the original spec text; accepted).** Reasons:
1. A PATRICIA trie serves **prefix** queries only. Everything-style **substring** matching is the dominant query and a trie cannot answer it (needs suffix tree/trigram, 5–20x the memory).
2. Per-node pointer/child overhead is ~40–60 B per name at millions of entries, worse cache locality, slow bulk build.
3. The directory hierarchy already *is* the path trie, stored as a `parent` column.

**Chosen structure (struct-of-arrays):**
- Column arrays for `FileRecord` fields; names in a contiguous UTF-8 **arena** in record order (original + case-folded copy).
- Sorted permutation `Vec<u32>` by folded name: filename-prefix queries and name-sorted output via binary search, sub-millisecond at any scale.
- Substring: SIMD scan (`memchr::memmem`, AVX2/NEON) over the folded arena, chunked across `rayon` threads; match offset → record via binary search on the offset column.
- Path-prefix/path-substring: resolve directory set (dirs are ~10–15% of records), then ancestor-check candidates via parent chain. Directory move/rename is O(1) (one record changes); no path strings to rewrite.
- `file_id → index` open-addressing hash (u32 slots, key compared against the `file_id` column) for USN/FSEvents updates.

**Concurrency — Decision D4: immutable base + delta overlay with RCU swap.**
- Readers take an `arc_swap::ArcSwap<Snapshot>` load (wait-free, no lock). A query never blocks on writers.
- Writer thread batches journal events (~20–50 ms window), builds a small delta (new records, tombstone bitmap, modified columns), publishes a new snapshot. When delta > ~1% of base, compaction rebuilds the base in the background and swaps.
- Query = base scan (skip tombstones) + delta scan. Rejected: global `RwLock` (writer starvation/stalls under journal bursts), per-shard locks (still blocks readers mid-update, complicates sorted permutation).

**Memory budget (arithmetic, avg name = 24 B UTF-8 assumed, to be measured on real data):**

| Component | Bytes/record |
|---|---|
| Fixed columns: file_id 8 + parent 4 + size 8 + mtime 8 + ctime 8 + attrs 4 + name_off 4 + name_len 2 + volume 1 (=47, pad 48) | 48 |
| Name arena, original case | 24 |
| Name arena, case-folded copy | 24 |
| Sorted-name permutation (u32) | 4 |
| id→index hash (u32 slot, 0.7 load) | ~6 |
| Tombstone/dir bitmaps | ~0.25 |
| **Total** | **~106** |

**[target] ≤ 110 B/record steady state, hard ceiling 128 B** (delta + compaction headroom).

| Scale | At 106 B | At 128 B ceiling |
|---|---|---|
| 1M files | 106 MB | 128 MB |
| 5M files | 530 MB | 640 MB |
| 10M files | 1.06 GB | 1.28 GB |

Lean knobs if over budget: drop `ctime` (−8 B), fold on the fly instead of storing the folded arena (−24 B, slower scan). Scope: this budget is the **index/service process**. The Tauri UI process (WebView2) is reported separately; WebView2 alone is typically 100–250 MB and is outside this budget. "Ultra-low footprint" is claimed for the indexer, not the whole UI stack.

## 0.3 What "under 10 ms" means

Three separate latency domains. Only the first has a 10 ms target.

| Domain | Scope | Target [target] | Status |
|---|---|---|---|
| A. Filename/path filter | In-memory index, time to first page (top 100 rows in current sort) inside the core process, p95 | **≤ 10 ms up to 5M records**; prefix queries < 1 ms at any size | To measure |
| A'. Total count | Complete match count / full sort of huge result sets | ≤ 50 ms at 5M, streamed after first page | To measure |
| B. Content search | Separate opt-in content index | p95 ≤ 100 ms up to ~1M documents, ≤ 1 s up to ~10M | To measure |
| C. NL/semantic | Local model, runs on Enter not per keystroke | NL parse ≤ 2 s p95 on 8-core CPU; embedding query ≤ 300 ms | To measure |

Honest ceiling for A: a substring scan of the folded arena is memory-bandwidth bound. 5M records ≈ 120 MB scanned; at ~20 GB/s effective across threads that is ~6 ms. At 10M it is ~12 ms, **over the bar** for worst-case (rare-match, unsorted-by-index) substring queries. Mitigations at ≥10M: early termination at 100 matches, first-byte/bigram bucket prefilter (opt-in, +memory). Keystroke-to-pixels is a **different** number (§0.9, UI budget).

## 0.4 Content search pipeline

- **Decision D5: `tantivy`** (Rust inverted index, bit-packed postings with SIMD decoding) for tokenized full-text and phrase queries, with `memchr::memmem` verification for literal substring on candidate docs. Stored on disk, memory-mapped; not in the filename arena.
- **Where SIMD actually applies:** (1) posting-list decode/intersection inside tantivy; (2) literal substring verification in candidate documents (`memchr`); (3) the filename scan of §0.2. Nothing else is called "SIMD-accelerated".
- **Not provided:** arbitrary substring/regex over unindexed content (would need a trigram index; deferred unless requested).
- **Extraction:**

| Type | Method |
|---|---|
| Text/code/markdown/csv/json | Direct read, encoding detection (`chardetng`), size cap (default 10 MB/file) |
| PDF | `pdfium-render` with bundled PDFium (permissive license). Text-less pages fall through to OCR (§0.6). xpdf's `pdftotext` exists on this machine but is GPL, so not bundled. |
| DOCX/XLSX/PPTX | `zip` + `quick-xml` (~300 LOC). Legacy .doc/.xls/.ppt **not supported** in v1 |
| Others | Skipped |

- **Job model:** opt-in per folder; resumable queue persisted in SQLite (`rusqlite`): `(file_id, mtime, size, status, attempts)`; one low-priority worker pool (default 1–2 threads, below-normal priority, pauses on battery); change events from the filename index re-enqueue changed files. Reuse of the prior-project job queue: **blocked on a path from you** (see Q6).

## 0.5 Local LLM: which capability

The two features are different. **Decision D6 (recommended): build natural-language query parsing first; semantic-similarity embeddings are a separate, optional Phase 2b.**

| | NL → structured query (recommended v1) | Embedding similarity (optional 2b) |
|---|---|---|
| Example | "photos from last summer with invoices in them" → `{type: image, date: 2025-06-01..2025-08-31, ocr_text: ~invoice}` | "documents about tax deductions" finds files not containing those words |
| Model | ~0.5–1.5B instruct model, GGUF quantized (Q4), via `llama-cpp-2` or `candle`; grammar-constrained JSON output | ~30–100M embedding model (bge-small/MiniLM class) via `ort` or `candle`; 384-dim int8 |
| Per-file cost | none | embedding per chunk: 384 B/vec + ANN graph overhead; heavy CPU backfill |
| Latency [target] | ≤ 2 s p95 on Enter | ≤ 300 ms query |
| Composes with A/B/OCR | yes, it only emits filters | separate result list |

Constraints: local-only inference; model is an opt-in download (hundreds of MB), never bundled in the installer; output validated against a schema (never executed as text); relative dates resolved from the system clock and locale, and hemisphere-dependent words ("summer") are ambiguous and are shown as an editable parsed-filter chip row so the user can correct them.

## 0.6 OCR

**Decision D7 (recommended): native OS OCR behind one trait** — `Windows.Media.Ocr` (WinRT via `windows` crate) on Windows, Vision `VNRecognizeTextRequest` on macOS. No 15–50 MB model bundle, better accuracy than default Tesseract, near-zero install footprint. **Tesseract** (prior work) is the optional cross-platform fallback if you want it; it is not installed here and needs bundled tessdata. Always background, opt-in per folder, 1 worker, below-normal priority, pauses on battery or when user input is active, size/dimension cap, per-image timeout, results stored in the content index with `source=ocr`. Needs your choice, see Q5.

## 0.7 Remote sources (separate domain)

- **Separate index instance per source**, same `FileRecord` column format plus `source_id`; **never merged into the local arena**. Persisted snapshot per source, so an offline source stays searchable and is labelled "stale as of <time>".
- **Query fan-out:** local results are returned first and never wait on remote. Each remote gets a hard per-query deadline (default 150 ms, runs against its own in-memory snapshot, so no network I/O in the query path). Network work happens only in sync jobs.
- **S3:** `aws-sdk-s3`, `ListObjectsV2` (1000 keys/page), parallel by prefix; credentials from the default AWS chain/profile, secrets never stored in Buster settings; "directories" are synthesized from key prefixes. Cost reference: 10M objects ≈ 10k LIST requests ≈ $0.05, time dominated by latency (minutes at 10M, parallelised). Sync = periodic or on-demand; no event notifications in v1.
- **Tailscale shares:** Buster does not implement SMB/NFS. It enumerates a path the OS has already mounted (UNC `\\100.x.y.z\share` or `/Volumes/...`). `std::fs` has no timeout, so enumeration runs on isolated worker threads that are abandoned on deadline. Reachability and peer names from Tailscale LocalAPI (`tailscale status --json`). Auth is the OS's.
- **UI:** remote results carry a source badge + freshness timestamp; unreachable source = greyed badge, never an error dialog.

## 0.8 Feasibility and scope-honesty checkpoint

| # | Requirement | Verdict |
|---|---|---|
| 1 | MFT parse + USN watcher on Windows | **Achievable.** Needs admin via service (D1). Custom parser required for speed |
| 2 | Filename filtering ≤ 10 ms | **Achievable, redefined:** first page, ≤ 5M records, substring; 10M is borderline (§0.3) |
| 3 | Radix/PATRICIA trie | **Not recommended** (D3). Replaced by arena + sorted permutation + SIMD scan |
| 4 | Lock-free concurrent updates | **Achievable** via RCU snapshot + delta (D4) |
| 5 | "Ultra-low footprint" | **Redefined as a number:** ≤ 110 B/record indexer; whole app incl. WebView2 is larger |
| 6 | macOS index | **Achievable, unverifiable here.** FDA permission; no Mac in this environment |
| 7 | SIMD content search | **Achievable, scoped:** tokenized full-text + literal verification; no unindexed regex |
| 8 | PDF/Office extraction | **Achievable** (pdfium bundle, OOXML only) |
| 9 | Local LLM | **Achievable for NL parsing**; embeddings optional; latency seconds, not ms |
| 10 | OCR | **Achievable**, native-OS recommended |
| 11 | S3 / Tailscale | **Achievable**; Tailscale = OS-mounted share enumeration only |
| 12 | Tauri allowlist | **Redefined:** Tauri v2 has capabilities/permissions, not v1 allowlist |
| 13 | WebGL2 topology map | **Questionable value** for ≤ ~50 nodes; SVG is sufficient (Q7) |
| 14 | Windows installer, signing | **Achievable**; real SmartScreen trust needs a paid code-signing cert (Q8) |
| 15 | Cross-platform acceptance | **Windows fully verifiable here; macOS out of scope** |

**Risks accepted knowingly**
- R1: macOS cannot be verified locally. Options: GitHub Actions macOS runner (functional + indicative perf), or your Mac. Phase 4 cross-platform criterion is unmet until one exists.
- R2: SYSTEM-level service = information-disclosure surface (D1). ACL-filtering or opt-in needed.
- R3: Custom MFT parser is the highest-correctness-risk component. Mitigation: `ntfs` oracle tests, `FSCTL_ENUM_USN_DATA` cross-check of name/parent sets, a VHDX fixture with edge cases (hardlinks, long attr lists, deleted-and-reused records).
- R4: "Reuse prior work" cannot be honoured without source paths (Q6).
- R5: Performance numbers above are targets, none is measured yet. Test corpora: real `C:` (size TBD), synthetic generator for 1M/5M/10M records in-core, VHDX with ~1M real files for the MFT path. Building 5M+ real files is slow and will be attempted on VHDX only if disk allows.
- R6: Next.js inside Tauri = static export only (`output: 'export'`), no server features, larger webview bundle than Vite. Accepted per spec.
- R7: Unsigned builds trigger SmartScreen and the service install looks suspicious without a signature.

## 0.9 Addenda decisions

### Product identity
Product name **Buster** in all user-visible strings. Workspace: `buster-core` (record, index, query), `buster-ntfs`, `buster-mac`, `buster-content`, `buster-nlq`, `buster-ocr`, `buster-remote`, `buster-indexd` (service), `buster-app` (Tauri), npm package `buster-ui`. Bundle identifier `com.buster.app` (placeholder, confirm). Prefixed crate names avoid a bare `buster` collision on crates.io (not yet checked).

### IPC (Phase 3 design fixed now)
- Tauri **v2**, capabilities scoped to: `search`, `search_page`, `cancel_search`, `index_status`, `settings_get/set`, `sources_*`, `jobs_*`. No fs/shell/http plugin exposed to the frontend. Path and query inputs validated in Rust (length, NUL, UNC/device-path rejection, canonicalisation).
- Search = **session with cursor**: `search_start(query) -> session_id` + first page; frontend requests `[offset, limit]` windows as the virtual list scrolls; backend holds u32 match ids only (5M matches = 20 MB). New keystroke increments a generation counter and cancels the old scan. Push via `tauri::ipc::Channel` for result updates and index status. No polling.
- Service↔app pipe protocol is the same command set; the Tauri process is a thin client in D1 mode.

### UI
- **Window backdrop: native Mica/Acrylic via `window-vibrancy`** (compositor-level, near-free) instead of CSS blur on large areas. CSS `backdrop-filter` only on sidebars/panels/header. Result list: opaque, high-contrast, static text, no animated type, row height fixed.
- Motion tokens: 150 ms (state change), 200 ms (panel), ease-out `cubic-bezier(0.2,0,0,1)`; results path has no animation. Framer Motion only on headings, empty/first-run states, panels. `prefers-reduced-motion` honoured.
- Virtualization: `@tanstack/react-virtual`, fixed row height, overscan ≤ 10.
- Keystroke budget [target]: keystroke → first painted page **p95 ≤ 50 ms at 5M records** (core ≤ 10 ms + IPC ≤ 5 ms + render ≤ 16 ms + slack), measured with `performance.now()` marks and the `PerformanceObserver` event-timing API, **with all glass/motion/map effects enabled** (Phase 3.4 criterion).
- First run: no index → full-window state "Building your index", per-volume progress, files/s, ETA, search box disabled-with-explanation or degraded-search when a partial index is searchable.
- Light/dark: semantic tokens (`--surface`, `--surface-glass`, `--blur`, `--text`, `--accent`), separate glass opacity/blur values per mode.
- **Icons — Decision D8 (needs confirmation before component work): Lucide** (ISC, tree-shakable) for all UI, status, action and file-type glyphs; file types by ~20 categories (document, image, code, archive, audio, video, sheet, slide, executable, folder, ...) tinted by token, **no Windows shell icons** (inconsistent style, slower). Tray, window, installer, uninstaller use one custom Buster mark (SVG master, multi-size ICO 16–256, plus monochrome tray variant).
- Network map: **SVG + Framer Motion** for ≤ 50 configured sources/peers (recommended); WebGL2 only if you want it (then it is lazily mounted, paused when hidden).

### Windows packaging
- Tauri bundler **NSIS** installer, per-machine, custom icon, installs and starts `buster-indexd`, WebView2 bootstrapper, Start Menu shortcut "Buster", uninstaller entry "Buster" in Apps & Features that **stops/removes the service, deletes index data (with checkbox to keep), removes tray autostart**. Product name, window title, tray tooltip, About dialog all "Buster". Code-signing step wired but needs a certificate (Q8).

## 0.10 Phase plan and checkpoints
P1 core + platform backends (Windows first) > P2 extended search > P3 IPC + UI > P4 integration/perf. Each phase ends with a measured-results table and ticked criteria before the next starts. Suggested Phase 1 order: (1) `buster-core` index + synthetic benchmark, which proves/disproves §0.3 early; (2) MFT scanner; (3) USN watcher + invalidation; (4) service + pipe + elevation UX; (5) macOS backend (CI-verified).

## Open questions (answered in 0.11)
- Q1. Accept D3 (no trie; arena + sorted permutation + SIMD scan)?
- Q2. Accept D1 (elevated Windows service + unelevated UI; one UAC at install)?
- Q3. Service result filtering: hide files the user cannot read (recommended), or show all names (Everything behaviour)?
- Q4. LLM scope: NL query parsing only (recommended), or also embeddings (2b)?
- Q5. OCR: native OS OCR (recommended), Tesseract, or both?
- Q6. Prior-project code for OCR / job queue / extraction: paths? If none, I rebuild.
- Q7. Topology map: SVG (recommended) or WebGL2?
- Q8. Code-signing certificate available? And macOS verification route: Mac, or CI runner only?
- Q9. Confirm icon set D8 (Lucide + custom Buster mark) and bundle id.

## 0.11 Decisions confirmed by user (2026-10-01) — supersedes conflicting text above

- **Scope: Windows only.** All macOS content (§0.1 macOS, R1, macOS parts of Q8, cross-platform criteria) is out of scope. No `buster-mac` crate.
- Q1: D3 accepted (arena + sorted permutation + SIMD scan, no trie).
- Q2: D1 accepted (service `buster-indexd` + unelevated UI, one UAC at install).
- Q3: **Show all names** (Everything behaviour). No ACL filtering. Risk R2 accepted knowingly: any local user of the UI sees names of files they cannot read. Document in About/first-run text.
- Q4: NL query parsing only. No embeddings (no Phase 2b).
- Q5: `Windows.Media.Ocr` only. No Tesseract.
- Q6: Rebuild job queue, extraction, OCR pipeline from scratch.
- Q7: SVG + Framer Motion topology map. No WebGL2 (3.4 combined-effects test runs with SVG map).
- Q8: Unsigned for now; signing step wired but disabled. SmartScreen warning expected.
- Q9: Lucide icon set + custom Buster mark; bundle id `com.buster.app`.

**Status: ADR CONFIRMED. Phase 1 may start** (order: buster-core + synthetic benchmark, MFT scanner, USN watcher + invalidation, service + pipe + elevation UX).
