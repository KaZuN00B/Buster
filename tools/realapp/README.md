# Real-app tests

Scripts that start a throwaway portable copy of Buster and drive it through WebView2's debug port. They cover what the
mock-backend browser tests cannot: rename, delete to the Recycle Bin, custom actions, and dragging files out of the window.

They use real input: `drag.mjs` moves the mouse pointer and drags between windows for about ten seconds, and `files.mjs`
starts PowerShell and puts one test file in your Recycle Bin. Run them from an elevated terminal (Buster reads the NTFS
master file table) and do not touch the mouse during `drag.mjs`.

1. Build the debug-port variant (never ship it). It gets its own identifier so it can run next to your own Buster:

   ```powershell
   $env:CARGO_BUILD_JOBS = 1
   $env:TAURI_CONFIG = Get-Content tools\realapp\tauri-debug-config.json -Raw
   ui\node_modules\.bin\tauri build --no-bundle
   Remove-Item Env:TAURI_CONFIG
   ```

2. Pick a work folder and put the build and the drop target there:

   ```powershell
   $env:BUSTER_RT_DIR = "$env:TEMP\buster-rt"
   New-Item -ItemType Directory -Force $env:BUSTER_RT_DIR | Out-Null
   Copy-Item target\release\buster.exe "$env:BUSTER_RT_DIR\BusterDbg.exe"
   cargo build -p buster-thumb --example drop_target
   ```

3. Install and run:

   ```powershell
   cd tools\realapp
   npm install
   npm run files
   $env:DROP_TARGET_EXE = (Resolve-Path ..\..\target\debug\examples\drop_target.exe)
   npm run drag
   ```

Each script prints `ok` or `FAIL` per check and ends with `ALL OK`. The copy lives in `%BUSTER_RT_DIR%\rt`.
