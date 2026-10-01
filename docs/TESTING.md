# Testing

## Automated tests

```powershell
cargo test --workspace --release    # about 35 unit tests across the crates
cd ui; npm run typecheck; npm run build
cargo fmt --all -- --check
```

CI (`.github/workflows/ci.yml`) runs all of these on a Windows runner for every push and pull request.

| Crate | What the tests cover |
|---|---|
| `buster-core` | Search semantics (case, Unicode, multi-term, path terms, path-only fast path against an exact check), create, delete, rename and folder moves through the overlay, compaction, type, extension, size and date filters, name-order listing, duplicates (hard links, skip lists, overlay), volume replacement |
| `buster-ntfs` | MFT record parsing: names and namespaces, sizes, attribute lists and extension records, fixups, run lists, corrupt input |
| `buster-walk` | Scan against a real directory walk, directory diffing (adds, removes, renames, kind changes, vanished directories), cancellation, the live change watcher |
| `buster-engine` | Exact top-K ordering across pages, filters in sessions |
| `src-tauri` | Settings validation and defaults |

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

## UI development without the backend

```powershell
cd ui; npm run dev
# open http://localhost:3000/?mock
```

The mock backend serves a fake 200,000-file index, fake duplicate groups and an in-memory settings store, so every screen can be built and screenshotted without touching real files. In mock mode `window.__mockMenu('settings')` behaves like choosing that menu item.

## Release checklist

1. `cargo fmt`, `cargo test --workspace --release`, `npm run typecheck`, `npm run build`.
2. Run the installer from a clean state; check it starts, shows first-run progress, asks for elevation when started normally, and uninstalls.
3. Check search, filters, thumbnails, Ctrl + scroll, preview pane, duplicate scan, Settings and the menu bar on the built executable.
4. Update `CHANGELOG.md`, bump the version in `Cargo.toml` (workspace), `src-tauri/tauri.conf.json` and `ui/package.json`.
5. Tag `vX.Y.Z` and push the tag; the release workflow builds the installer, the portable executable and `SHA256SUMS.txt`. Download them, verify the hashes, and smoke-test the portable executable.

## Screenshots and logs

Never publish screenshots or logs that contain real file names or paths. Use generated sample files, or the mock backend.
