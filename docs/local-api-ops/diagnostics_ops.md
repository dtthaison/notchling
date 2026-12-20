## `diagnostics.report`

How heavy Notchling is right now, and, when asked, what is over its budgets (#510). Agent tier, read only, no switch; `notchling diagnostics [--check] [--budgets <file>] [--json]` prints it and exits 1 under `--check` when a budget is over.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `diagnostics.report` | agent | `{check?, budgets?}` | `{app, daemon, helpers, caches, check?}` |

- `app` is `null` when the app is not running or its `app/footprint.json` is older than three minutes; else the report `status --json` shows under `app` (`pid`, `footprintBytes`, `residentBytes`, `peakFootprintBytes`, `cpuPercent` and `chatDrawsPerSec` over the last `windowSecs`, `ageSecs`) plus `uptimeSecs` and `binaryBytes` (the size of its program file) when they can be read.
- `daemon` is `{pid, footprintBytes, residentBytes, cpuPercent, uptimeSecs, binaryBytes}`. `footprintBytes` is macOS only; `residentBytes` falls back to the process list. `cpuPercent` is CPU time over the time since the daemon started, not a recent window. A field that can't be read is `null`.
- `helpers` is `[{name, pid, residentBytes}]` for the running `embed`, `agy-sidecar`, `agent` and `ptyhost` processes, found in the process list (`ps`) by program name and first argument, sorted by name.
- `caches` is `[{name, bytes}]` for `daemon/search.db`, `daemon/vectors.db`, `models`, `daemon/usage.db` and `daemon/events.db` in the data folder; one that doesn't exist is left out.
- `check` is present only with `check: true`: `{over, ok, skipped}`. `over` and `ok` are `[{name, limit, measured}]` against the budgets in `perf-budgets.toml` (built into the program; `budgets` is another file's text in the same shape, refused with `bad_request` when it is not valid). `skipped` is `[{name, why}]`: `bench` (`cold_start_ms` and `chat_scroll_frame_ms` come from the benches, not from a running app), `no_app`, `unread`, or `age` (the app counts as young under an hour and is held to `app_memory_start_mb`, after that to `app_memory_day_mb`; the other one is skipped). Memory is the footprint when there is one, else the resident size; a megabyte is 1,000,000 bytes.
