---
kind: feature
---

Release builds are now smaller. They link with thin LTO, one code unit per crate and stripped symbols, and panics behave as before. A new script, `tools/perf/sizes.sh <Notchling.app> <results.json>`, writes the app and daemon binary sizes of a built bundle in megabytes. `python3 -m guard perf --results <results.json>` then fails when either is over its budget in `perf-budgets.toml`.
