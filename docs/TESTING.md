# Testing

## Automated tests

```powershell
cargo test --workspace --release    # about 50 Rust unit tests across the crates (plus 10 for the filter syntax in `ui`)
cd ui; npm run typecheck; npm run test; npm run build
cargo fmt --all -- --check
```

CI (`.github/workflows/ci.yml`) runs all of these on a Windows runner for every push and pull request.

| Crate | What the tests cover |
|---|---|
| `buster-core` | Quoted phrases, created-date and attribute filters, relevance ranking and its shortcut (compared with the full ranking on pseudo-random data), snapshot write and read round trip and rejection of damaged data, folder rules (excluded and included paths, skipped names, ancestors kept, live changes with a child before its parent, state persistence), search semantics (case, Unicode, multi-term, path terms, path-only fast path against an exact check), create, delete, rename and folder moves through the overlay, compaction, type, extension, size and date filters, name-order listing, duplicates (hard links, skip lists, overlay), volume replacement |
| `buster-ntfs` | MFT record parsing: names and namespaces, sizes, attribute lists and extension records, fixups, run lists, corrupt input |
| `buster-walk` | Scan against a real directory walk, directory diffing (adds, removes, renames, kind changes, vanished directories), cancellation, the live change watcher |
| `buster-engine` | Exact top-K ordering across pages, filters in sessions, the saved index file (round trip, other version, other rules, truncated and garbage files) |
| `src-tauri` | Settings validation and defaults, folder-rule and shortcut validation, upgrade from a settings file without `setupDone`, the sign-in task file (UTF-16 with byte order mark, escaping) |

## Live checks on a real volume

These need an **elevated** terminal and read your real disk.

```powershell
# Scan C:, compare a sample with the file system, and measure live-update latency
cargo run --release -p buster-ntfs --example scan -- C

# Compare the MFT scan with a full directory walk (use a scratch volume for a strict result)
cargo run --release -p buster-ntfs --example verify -- C "c:\system volume information" "c:\$recycle.bin"

# Watch status and drive transitions; delete a USN journal or plug a drive while it runs
cargo run --release -p buster-engine --example rebaseline -- 60

# Folder-walk speed on any tree
cargo run --release -p buster-walk --example walkbench -- "C:\Windows" 8

# Cold start, then a warm start from the saved index (writes and deletes its own index file)
cargo run --release -p buster-engine --example restart

# Drag-out: opens a small drop-target window, presses the mouse on it (the pointer moves for about a second) and drags a
# temp file out of Buster's code onto it. Prints OK when the window received the file as a real file drop.
cargo run -p buster-thumb --example drag_selftest
```

`verify` on a live system drive shows a few dozen differences from files created or deleted while it ran; on a quiet scratch volume the difference should be zero.

## Testing the drive paths safely

Do not experiment on real drives. Use virtual disks:

```powershell
# exFAT test drive (elevated). Put these lines in a text file and run: diskpart /s file.txt
create vdisk file="C:\Temp\bt_exfat.vhdx" maximum=300 type=expandable
attach vdisk
create partition primary
format fs=exfat quick label=BTEXFAT
assign letter=W
```

Replace `exfat` with `fat32` for FAT32. Start Buster, add and remove files on `W:`, then `select vdisk file=...` and `detach vdisk` to simulate unplugging, and `attach vdisk` to plug it back in. Delete the `.vhdx` when done. A network drive can be simulated with a local share (`net share`, then `net use Z: \\localhost\share`); remove both afterwards.

Do not test the duplicate finder on real folders. Create files in a scratch folder, give them different modification times, and check the group order, the refusal to remove every copy, and the Recycle Bin result.

## Testing startup, setup and folder rules

Use a throwaway copy of the program so your own settings and saved index stay untouched: copy `buster.exe` to an empty folder and create an empty `portable.flag` next to it. Settings and the saved index then live in that folder.

1. First start: the wizard appears and nothing is scanned (no disk activity, no `index.bin`). Finish it with "Only the folders I choose" and one folder: only files under that folder are found.
2. Close Buster (File > Exit). `index.bin` appears. Start it again: the file list is there almost at once and the wizard does not return. Create a file in the folder while Buster is closed; it shows up after the start.
3. Settings > Indexing: add the folder to "Never index these folders" and Apply. The index shrinks and a new file in it never appears.
4. Settings > General: with Buster elevated, switch Start with Windows on, check `schtasks /Query /TN Buster /XML`, switch it off and check the task is gone. Pick a shortcut, hide the window with the close button (with "keep running" on), and press the shortcut.
5. Delete the folder afterwards, and the task if a test left one (`schtasks /Delete /TN Buster /F`).

## Testing the quick search bar

Same throwaway portable copy as above, plus a build whose WebView2 has a debug port (set `TAURI_CONFIG` to a window list with `additionalBrowserArgs: "--remote-debugging-port=9333 ..."` while building; both windows then share it) so a script can drive the pages. Seed `settings.json` with `setupDone: true` and a shortcut (Ctrl+Shift+Space is usually free), start the copy, and:

1. Press the shortcut: the bar appears centered on the screen with the mouse, in front, without a menu bar, and its box has focus. Time the first press (creates the window) and later ones.
2. Type a name that several test files share and check the order: exact name, name start, word start, inside a word.
3. Enter on a folder opens an Explorer window; Ctrl+Enter on a file shows its folder; Shift+Enter puts the full path on the clipboard (save and restore the clipboard around the test, and never test Enter on a text file: it opens as a tab in your own Notepad); Alt+Enter shows the main window with the same text.
4. The shortcut toggles, clicking another window and Esc close the bar; with "Shortcut opens: main window" it shows the main window instead.
5. `Buster.exe --query text` from a second process shows the bar with that text in the running copy and exits.
6. Idle clean-up: start the copy with the environment variable `BUSTER_QUICK_IDLE_SECS=16` (default 600), open and close the bar, wait; its window disappears, and the next press creates it again and it works.

## Testing selection, export and the trust tools

On the same debug build: search for three seeded files and call `copy_selection` (`files`, `paths`, `names`) and `export_results` (`paths`, `csv`, `clipboard`) from the page, then read the clipboard with `Get-Clipboard -Format FileDropList` and `Get-Clipboard -Raw` (back up your own clipboard text first and restore it afterwards; ask for a fresh search id before each call, because the open window re-runs its own search when the index changes). Call `explain_path` for an indexed file, a missing file, a non-path and an absent drive; turn on `set_paused`, create a file, check it is not found, resume and check it appears; check `activity_log` has the scan, pause and resume; check `folder_weights` returns real folders; turn on the developer-folder rule and check `explain_path` names `node_modules`. The save dialog is not automated: click Export > Save as CSV once by hand.

## Real-app scripts

`ui/realapp` holds scripts that drive the real app through the debug port: rename, delete to the Recycle Bin, custom actions, and dragging files out of the window onto a real drop target (`drop_target` example). They use real input and are described in `ui/realapp/README.md`.

## Testing the background service

On a scratch NTFS volume (see the scratch disk section above), as administrator: `cargo run -p buster-ntfs --example service_selftest -- V` serves the pipe from the test process and checks a scan through it against a direct scan (identical records), the journal position checks, a live create and rename, and that a stop is honoured within two seconds.

`ui/realapp/service.mjs` (see `ui/realapp/README.md`) installs the real service for a throwaway copy and checks the window running without administrator rights: it asks for permission, notices the service and indexes through it without a restart, follows creates, renames and deletes, survives `sc stop` and `sc start`, and installs and removes the service from the window. Start the unprivileged copy with `RESTRICTED_EXE` set to the `run_restricted` example (it removes the Administrators group and privileges from the token, which also works on a PC where UAC is off); on a PC with UAC on the script uses `explorer.exe` instead. The script deletes the service when it ends.

## Screenshots for the README

The pictures in `docs/screenshots` are regenerated, never edited by hand, and show only generated demo data. `ui/realapp/make-demo.py` (needs Pillow: `pip install pillow`) writes the demo folder C:\BusterDemo of gradient photos, small PDFs, copies for the duplicate finder and some text and code files. `ui/realapp/screenshots.mjs` then takes the pictures that need the real app (thumbnails, content search with the text preview, the right-click menu, the quick bar, duplicates, Settings with the background service) with the debug-port build described in `ui/realapp/README.md`, indexing only the demo folder. `ui/browser/screenshots.mjs` takes the settings screens from the mock backend: `npm run test:browser -- screenshots.mjs`. Look at every picture before committing it, and delete the demo folder afterwards.

## Browser tests of the UI

`npm run test:browser` (in `ui`, after `npm run build`) serves `ui/out` and runs every `ui/browser/*.test.mjs` in headless Chrome against the mock backend, one file at a time, and prints `ok` or `FAIL` per check. CI runs it on every push. `npm run test:browser -- preview` runs only the files whose name contains `preview`. Set `CHROME_PATH` if Chrome is not in its usual place. New tests start with `const { page, check, finish } = await open()` from `lib.mjs` and end with `await finish()`.

Older notes on the same idea:

The checks that matter are written as small scripts against the mock backend: typed filters and chips, completions, the quick bar's keys, saved and recent searches, Alt+Up/Down, the Narrow bar, and the "nothing matches" suggestions. Real-app scripts then repeat the important ones against the real index (a unique name for every test file, because your own disk has files named almost anything).


`http://localhost:3000/?mock` (and `/quick.html?mock`, `/?mock&setup`) run the whole UI against the mock backend; the quick bar records its backend calls in `window.__quick`, and `window.__mockQuickShow('text')` behaves like pressing the shortcut. Drive them with any headless Chrome.

## UI development without the backend

```powershell
cd ui; npm run dev
# open http://localhost:3000/?mock
```

The mock backend serves a fake 200,000-file index, fake duplicate groups and an in-memory settings store, so every screen can be built and screenshotted without touching real files. In mock mode `window.__mockMenu('settings')` behaves like choosing that menu item, and `http://localhost:3000/?mock&setup` starts like a first run (the wizard, then a fake scan).

## Release checklist

1. `cargo fmt`, `cargo test --workspace --release`, `npm run typecheck`, `npm run build`.
2. Run the installer from a clean state; check it starts, shows the setup wizard and then first-run progress, asks for elevation when started normally, starts instantly the second time, and uninstalls (including the sign-in task if you switched Start with Windows on).
3. Check search, filters, thumbnails, Ctrl + scroll, preview pane, duplicate scan, Settings and the menu bar on the built executable.
4. Update `CHANGELOG.md`, bump the version in `Cargo.toml` (workspace), `src-tauri/tauri.conf.json` and `ui/package.json`.
5. Tag `vX.Y.Z` and push the tag; the release workflow builds the installer, the portable executable and `SHA256SUMS.txt`. Download them, verify the hashes, and smoke-test the portable executable.

## Screenshots and logs

Never publish screenshots or logs that contain real file names or paths. Use generated sample files, or the mock backend.

## Testing search operators

- `cargo test -p buster-core` covers `!`, `|`, `*`, `?`, `regex:` and their combinations (`patterns_alternatives_not_and_regex`), including a two-byte character under `?`, a broken expression, and the quote rule for a literal `!`.
- `npm test` covers the highlight words and the `regex:` completion; the mock backend understands the same operators, so the "Cannot search for that" message can be checked in a browser.
- On a real index (1.5 M records) the worst cases, where every record is looked at (a pattern, a regex or a negation that matches nothing), answer in 15 to 50 ms.

## Testing pinned and recent files

- `cargo test -p buster-app` covers de-duplication, the 100 and 30 caps, move-to-front, and cleaning a hand-edited `library.json`.
- The mock backend serves a pinned and a recent list, so the dialog, the Pin menu item and the selection-bar button can be driven in a browser.
- On the real app: pin from a search, list, refuse a stale search id, an out-of-range index, an unknown list and an unknown action, open (a real Notepad window opens; close it), a deleted file shown as missing, restart persistence, "Remember my searches" off erasing recent while pins stay. Opening a file starts its default program, so run that step by hand-watching the screen.

## Testing the Windows menu

- The mock backend records the `shell_menu` call, so the context-menu item and Shift+F10 can be checked in a browser (`shell-test.mjs`).
- On the real app (`rt11.mjs`) the script moves the mouse, opens the native menu, takes a screenshot of it, closes it with Esc, then opens it again and types `r` to run Properties and checks that the Properties window appears. It only types while the call is still waiting, so keys never go to another program. Look at the two screenshots: with the setting off there must be no Cut, Rename, Create shortcut or Delete; with it on they must be there.
- It needs a free desktop: do not use the mouse or keyboard while it runs.

## Testing search inside files

- `cargo test -p buster-engine content` covers matching (case, phrases across a line break, Unicode, UTF-16 and BOM, binary skip), a real job over temporary files, cancelling, and sessions (name part narrows the files, several texts, sort key ignored).
- `content-test.mjs` drives the UI against the mock backend: off by default, the Settings switch, progress with Stop, the final count.
- `rt12.mjs` on the real app (progress events are read inside the page): off by default, text/code/UTF-16 found, binary and non-matching skipped, two texts, a named type, export, a big search that is replaced (its events must stop), Stop, and a full timed run over the whole index. It pauses live updates first so the window does not replace the search under test.
