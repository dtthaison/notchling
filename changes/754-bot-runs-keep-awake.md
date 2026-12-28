---
kind: fix
---

A bot's own run now keeps the Mac awake while it really runs without showing a session row, badge or sound, and stops counting when it ends, crashes or the daemon restarts. Evals can be stopped with `notchling checks eval stop <run>` (`checks.evals.stop`), keeping what was measured and reporting `stopped` in `show`. (Fixes #754)
