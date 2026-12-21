# term: notes for agents

## Why the code is this way

The code carries no comments (see [AGENTS.md](../../AGENTS.md)). What a change could break without knowing it, by file:

- `crates/term/Cargo.toml`: Never add `notchling-engine`, `notchling-locale`, `notchling-events` or `notchling-work`: ptyhost links this crate so that an engine edit does not rebuild the terminal host (`tools/guard/tests/test_crate_deps.py`). A helper both need goes here and the engine re-exports it (`pub use notchling_term::...`) so no other crate changes its imports.
- `crates/term/src/pty/mod.rs::PtyCommand`: `args` and `cwd` are public only because the engine's reply tests read them; the other fields stay crate-private.
- `crates/term/src/`: The notes for the terminal files (`input_box.rs`, `screen_dialog.rs`, `permission_dialog.rs`, `ask_dialog.rs`, `pty/unix.rs`, `width.rs`, `keys.rs`, `live.rs`, `shell_output.rs`) are in [crates/engine/AGENTS.md](../engine/AGENTS.md) until they move here.
