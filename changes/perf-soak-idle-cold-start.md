---
kind: feature
---
Notchling's weight is now measured by runs, not only by a live report. `tools/perf/soak.sh <results.json>` opens a window over a fixture of 50 sessions, runs Chat idle for 10 seconds (CPU, memory, time to the first frame) and opens and closes the 50 sessions 100 times (memory must level off), writes the numbers as JSON and exits 1 over a budget in `perf-budgets.toml`, including the 300 ms cold start. `notchling perf check [--results <file>] [--json]` and the `perf.check` op read the latest results and exit 1 when one is over. A pull request that changes the app or its kit runs Chat's render bench on the maintainer's Mac and fails when a mode is more than 10% slower than main's last result or the scroll frame is over its budget.
