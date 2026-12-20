---
kind: feature
---
`notchling diagnostics` shows how heavy Notchling is right now: the app's memory, peak memory, CPU and how often Chat draws, the daemon's memory and CPU, the size of the app and daemon programs, the memory of the helper programs (embed, Antigravity sidecar, agent, terminal host) and the size of the caches. `--check` compares them with the budgets in `perf-budgets.toml` (cold start 300 ms, app memory 150 MB after start and 400 MB after a day, idle Chat under 2% CPU, daemon 150 MB, app under 30 MB, daemon under 40 MB) and exits 1 when one is over. Agents read the same report with the `diagnostics.report` op, and `python3 -m guard perf` checks measured results against the budgets in CI.
