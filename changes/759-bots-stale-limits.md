---
kind: fix
---
Bots are no longer held indefinitely when Antigravity usage numbers are old. Notchling asks to read inactive accounts again at most once per 30 minutes in the background, lets a model run on stale numbers when its own pool has no active limit hit, falls back to the next configured tool when one has no headroom, and says clearly in `bot show` when a hold is due to out-of-date limits.
