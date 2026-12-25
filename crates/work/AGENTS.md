# work: notes for agents

`notchling-work` holds the work logic above the engine: bots, Checks, delivery, the delegate ledger, GitHub and releases.

## Why the code is this way

The code carries no comments (see [AGENTS.md](../../AGENTS.md)). What a change could break without knowing it, by file:

- `crates/work/src/checks/mod.rs::scan`: The Project Checks scorecard (#345, phase 0) is a pure function of a file list and bounded reads (64 KiB a file, 4,000 reads a rule, 200,000 paths): it never runs a process, so it walks the folder instead of `git ls-files`, and takes a `Spawner` only so a test can pass one that panics. `scannedAt` is left out here so the same files give the same scorecard; the daemon stamps it. Folders named `fixtures`, `testdata` or `__fixtures__` are skipped, or this repository's own fixture repos would read as its packages, and a Rust package in a folder named `fuzz` is a cargo-fuzz harness, not a package. A stack item is judged per package (its own files, config files in folders above it, and `.github/`) and then over all of them: present in every package is present, in some is partial. A CI line counts for every package of its stack. Layer ids `L1-shape`…`L7-judgment` and item ids are read by agents and later phones: add, never rename. A layer with no core item (L4, L5) is `optional` when nothing is found, so it never lowers the summary.
- `crates/work/src/checks/packages.rs::find`: A `package.json` with `workspaces`, or next to `pnpm-workspace.yaml`, is a JS workspace root, not a package; an `.xcodeproj` under an `ios` or `macos` folder of a Flutter or React Native package belongs to that package. `DiskFiles` never lists or reads through a symlink (each part of the path is checked, then opened with `O_NOFOLLOW`), and a config in a dot-folder (`.cargo/`, `.fvm/`) counts for every package under the folder that holds it (`detect.rs::package_scope`).
