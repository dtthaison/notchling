---
kind: feature
---
Every op that `notchling capabilities` reports as app-only now has a written reason in `docs/app-only.toml`: kept for the user on purpose, reachable another way, or plain app wiring. A new check (`GUARD-APP-ONLY-REASON`) fails on an app-only op without a reason, a stale entry, and a Settings control marked as wiring.
