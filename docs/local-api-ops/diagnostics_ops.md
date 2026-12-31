## `diagnostics.report`

How heavy Notchling is right now, and, when asked, what is over its budgets (#510). Agent tier, read only, no switch; `notchling diagnostics [--check] [--budgets <file>] [--json]` prints it and exits 1 under `--check` when a budget is over.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `diagnostics.report` | agent | `{check?, budgets?}` | `{app, daemon, helpers, caches, counters, check?}` |

- `app` is `null` when the app is not running or its `app/footprint.json` is older than three minutes; else the report `status --json` shows under `app` (`pid`, `footprintBytes`, `residentBytes`, `peakFootprintBytes`, `cpuPercent` and `chatDrawsPerSec` over the last `windowSecs`, `ageSecs`, and, when the app could count them, `heapUsedBytes`, `heapAllocatedBytes`, `textureBytes`, `gpuBytes` (what macOS charges the app for the GPU: textures, buffers and about 40 MB of the driver's own, held until a second after the last frame) and `surfaceBytes` (the pictures its windows show, and other purgeable memory in use)) plus `uptimeSecs` and `binaryBytes` (the size of its program file) when they can be read.
- `daemon` is `{pid, footprintBytes, residentBytes, heapUsedBytes, heapAllocatedBytes, cpuPercent, uptimeSecs, binaryBytes}`. `footprintBytes`, `heapUsedBytes` and `heapAllocatedBytes` are macOS only; `residentBytes` falls back to the process list. `cpuPercent` is CPU time over the time since the daemon started, not a recent window. A field that can't be read is `null`.
- `helpers` is `[{name, pid, residentBytes}]` for the running `embed`, `agy-sidecar`, `agent` and `ptyhost` processes, found in the process list (`ps`) by program name and first argument, sorted by name.
- `caches` is `[{name, bytes}]` for `daemon/search.db`, `daemon/vectors.db`, `models`, `daemon/usage.db` and `daemon/events.db` in the data folder; one that doesn't exist is left out.
- `counters` is `{usageKeys, recordsParsed}`: the message keys the daemon's usage count holds now (0 when it isn't loaded: it is saved and dropped 10 minutes after the last `cost.summary`) and the delegation record files parsed since the daemon started.
- `check` is present only with `check: true`: `{over, ok, skipped}`. `over` and `ok` are `[{name, limit, measured}]` against the budgets in `perf-budgets.toml` (built into the program; `budgets` is another file's text in the same shape, refused with `bad_request` when it is not valid). `skipped` is `[{name, why}]`: `bench` (`cold_start_ms` and `chat_scroll_frame_minstructions` come from the benches, not from a running app), `no_app`, `unread`, or `age` (the app counts as young under an hour and is held to `app_memory_start_mb`, after that to `app_memory_day_mb`; the other one is skipped). Memory is the footprint when there is one, else the resident size; a megabyte is 1,000,000 bytes.

## `perf.check`

The latest idle, soak and cold start results against the budgets (#510). Agent tier, read only, no switch; `notchling perf check [--results <file>] [--budgets <file>] [--json]` prints it and exits 1 when a result is over a budget or the soak's memory kept growing.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `perf.check` | agent | `{results?, budgets?}` | `{found, check, results?, ageSecs?, leveled?, detail?}` |

- `tools/perf/soak.sh <results.json>` writes the results (`cold_start_ms`, `app_memory_start_mb`, `app_memory_day_mb`, `idle_cpu_chat_percent`, each named like its budget) and `<results.json>.detail.json` (the soak's memory samples and `soak.leveled`). The op reads `perf/results.json` and `perf/results.json.detail.json` in the data folder; `results` is an object of the same shape given in the call instead, and `budgets` another budgets file's text, refused with `bad_request` when it is not valid.
- `found` is `false` when there is no results file; `check` then lists every budget as skipped.
- `check` is `{over, ok, skipped}` like `diagnostics.report`'s: `over` and `ok` are `[{name, limit, measured}]`, `skipped` is `[{name, why}]` with `why` `not_run` for a budget no run measured. `leveled` is the soak's verdict (memory grew by at most 25 MB between the middle and last third of the run); a `false` fails the command like an over budget. `ageSecs` is the age of the results file.
