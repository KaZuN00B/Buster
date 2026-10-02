# Roadmap

Ordered by expected value. Nothing here is a promise; see open issues for progress.

## Phases (current plan)
1. **Make it yours** (done): menu bar, settings file, themes, custom file types, file-type catalog.
2. **Find and clean** (done; the duplicate list shows the 2000 largest groups, paging is planned): duplicate finder (newest kept, Recycle Bin only), size and date filters, largest files.
3. **Every drive** (done): USB, exFAT, FAT32 and network drives, drives that come and go.
4. **Docs and release** (done): user guide, architecture, results, testing guide, v0.2.0.
5. **Set it up once** (done): saved index with instant starts, first-run setup wizard, folder rules, start with Windows, tray and global shortcut, v0.3.0.
6. **Find faster** (done): quick search bar, typed filters with chips and completions, quotes, Best match sort, "nothing matches" suggestions and a coverage line, the Narrow bar (folders, types, years), saved and recent searches. Next: multi-select with copy and drag out, the Explorer context menu, recent files opened from Buster, an index weight map, a "is this path indexed?" check, an activity log, pause and resume, export of results, boolean and regex search.
7. **Work with results** (done, 0.4.0 to 0.6.0): operators and regular expressions, opt-in search inside files with a line, a count and a text preview, pinned and recent files, the Windows menu, custom actions, opt-in rename and delete, drag-out, the optional background service so the window needs no administrator rights, browser tests in CI.

## Next (after v0.6.0)
1. **Background service** (first part done in 0.6.0: the window runs without administrator rights and reads the file table through an optional service). Still to do: let the service keep the index live while no window is open. The saved index and the sign-in task are done; see ADR section 0.1 (D1) for the service design.
   - Incremental saving of the saved index (today it is rewritten in full, about 0.8 s).
   - An in-app update check (needs a public repository or a token), code signing, winget and Scoop manifests.
   - A trigram content index, if reading files while searching proves too slow.
   - Journal-less resume for walked drives (today they are walked again on every start).
2. **Name-ordered default results.** Rank name-prefix matches first and use the sorted-name permutation for cheap ordered output.
3. **Faster path queries.** Path-only queries currently rebuild the path of every directory per query (about 170 ms at 1.4M files). Cache directory paths per index snapshot to bring this to single-digit milliseconds.
4. **Better document previews.** Bundle PDFium for PDFs without a third-party handler; use the embedded thumbnail of Office files.

## Later
5. **Content search in documents.** Text and code files are searched while you search (done, opt-in); an index of PDF and Office content (Tantivy) is not.
6. **OCR for images** using the built-in Windows OCR engine, feeding the content index.
7. **Natural-language queries.** A small local model that turns "photos from last summer with invoices" into filters. Local only.
8. **Explorer-like actions.** Shell context menu, drag and drop out, multi-select, rename and delete are done; keyboard navigation in the grid is partly done.
9. **More filters.** Date and size filters and the duplicate finder are done; more are welcome as issues.
10. **More shortcut choices** (today: a list of five) and a tray menu with recent searches.
11. **Remote sources.** S3 and Tailscale shares as clearly marked, separately indexed sources, with a status map.
12. **Packaging.** Code signing, winget and Scoop manifests, update channel.

## Non-goals (for now)
- macOS and Linux support.
- Indexing file contents by default (always opt-in).
- Any cloud service or telemetry.
