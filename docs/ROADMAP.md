# Roadmap

Ordered by expected value. Nothing here is a promise; see open issues for progress.

## Phases (current plan)
1. **Make it yours** (done): menu bar, settings file, themes, custom file types, file-type catalog.
2. **Find and clean** (done; the duplicate list shows the 2000 largest groups, paging is planned): duplicate finder (newest kept, Recycle Bin only), size and date filters, largest files.
3. **Every drive** (done): USB, exFAT, FAT32 and network drives, drives that come and go.
4. **Docs and release** (done): user guide, architecture, results, testing guide, v0.2.0.

## Next (after v0.2.0)
1. **Background service and saved index.** Run the indexer as a Windows service (one UAC prompt at install, none per launch) and persist the index so startup is instant instead of a 4 to 6 s rescan. See ADR section 0.1 (D1).
2. **Name-ordered default results.** Rank name-prefix matches first and use the sorted-name permutation for cheap ordered output.
3. **Faster path queries.** Path-only queries currently rebuild the path of every directory per query (about 170 ms at 1.4M files). Cache directory paths per index snapshot to bring this to single-digit milliseconds.
4. **Better document previews.** Bundle PDFium for PDFs without a third-party handler; use the embedded thumbnail of Office files.

## Later
5. **Content search.** Opt-in background job indexing text, PDF and Office content (Tantivy).
6. **OCR for images** using the built-in Windows OCR engine, feeding the content index.
7. **Natural-language queries.** A small local model that turns "photos from last summer with invoices" into filters. Local only.
8. **Explorer-like actions.** Shell context menu, drag and drop out, multi-select, rename and delete, keyboard navigation in the grid.
9. **More filters.** Date ranges, size ranges, duplicate finder.
10. **Global hotkey** to summon Buster, tray hide and show.
11. **Remote sources.** S3 and Tailscale shares as clearly marked, separately indexed sources, with a status map.
12. **Packaging.** Code signing, winget and Scoop manifests, update channel.

## Non-goals (for now)
- macOS and Linux support.
- Indexing file contents by default (always opt-in).
- Any cloud service or telemetry.
