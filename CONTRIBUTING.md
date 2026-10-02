# Contributing to Buster

Thanks for your interest. Buster is a small project; clear bug reports, focused pull requests and honest measurements are the most useful contributions.

## Ground rules

- Be kind. This project follows the [Code of Conduct](CODE_OF_CONDUCT.md).
- For anything larger than a bug fix, open an issue first so we can agree on the approach. The design decisions live in [docs/ADR-0001-architecture.md](docs/ADR-0001-architecture.md); please read the relevant section before proposing changes to the index, privilege model or IPC.
- Performance claims need numbers. If you say a change is faster, include what you measured, on what hardware, and how.
- Never commit file listings, screenshots or logs containing personal data. Use generated sample files or the mock backend for screenshots.
- Anything that deletes, moves or changes user files (the duplicate finder, Rename and Delete in `changes.rs`, moves by drag) needs extra care: keep their safety rules intact (confirmation, Recycle Bin, never overwrite, off unless the user allowed it), test on scratch folders only, and describe the failure modes in the pull request.

## Development setup

Requirements: Windows 10/11 x64, Rust stable (MSVC), Node.js 20+, WebView2 runtime.

```powershell
git clone https://github.com/KaZuN00B/Buster.git
cd Buster
cd ui; npm ci; cd ..
cargo test --workspace --release
```

Run the desktop app in development:

```powershell
.\ui\node_modules\.bin\tauri dev     # needs an elevated terminal to index
```

Work on the UI alone with a fake backend: `cd ui && npm run dev`, then open `http://localhost:3000/?mock`. Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the crates fit together and [docs/TESTING.md](docs/TESTING.md) for live checks, safe ways to test drives and duplicates, and the release checklist.

Low on memory? Use `set CARGO_BUILD_JOBS=2`; building the `windows` crate can exhaust small page files.

## Checks before opening a pull request

```powershell
cargo fmt --all -- --check
cargo test --workspace --release
cd ui; npm run typecheck; npm test; npm run build; npm run test:browser
```

CI runs the same checks on Windows (the browser tests need Chrome; set `CHROME_PATH` if it is not in its usual place). Changes to what the real app does (rename, delete, actions, drag-out, the background service) should also run the scripts in `ui/realapp` (see its README); they use real input. Changes to `buster-ntfs` should also be run against a real volume (elevated), and changes to `buster-walk` or drive handling against a virtual disk (see [docs/TESTING.md](docs/TESTING.md)):

```powershell
cargo run --release -p buster-ntfs --example verify -- C
```

For risky changes to MFT parsing, test against a scratch NTFS volume (a small VHDX) rather than your system drive.

## Code style

- Rust: `cargo fmt` defaults, no `unsafe` without a comment stating the invariant, no `unwrap()` on I/O results in non-test code.
- Keep comments for the why (invariants, limits, trade-offs). Mark deliberate shortcuts with `ponytail:` followed by the ceiling and the upgrade path.
- TypeScript: strict mode stays on. Result rows must stay static and instantly readable; no animated text in the result path, and motion timings come from `ui/lib/motion.ts`.
- Add a test with any non-trivial logic (parsers, query semantics, index updates).

## Commit messages and pull requests

- Use short, imperative commit subjects (`Fix fixup check for 4 KB records`). Conventional Commit prefixes are welcome but not required.
- Describe what changed and why, how you tested it, and any user-visible effect. Link the issue it closes.
- Keep pull requests focused; unrelated cleanups belong in separate PRs.

## Reporting bugs

Use the bug report template. The most helpful details: Buster version, Windows version, whether Buster was elevated, the query you typed, what you expected, and what happened. Do not attach logs that contain private file names.

Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## License

By contributing you agree that your contributions are licensed under the [MIT License](LICENSE).
