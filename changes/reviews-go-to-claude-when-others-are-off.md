---
kind: fix
---

When Codex and Antigravity are off, out of room or no longer offer the picked model, delegated reviews now go to a Claude account that is turned on for delegated work, instead of stopping with "no model for review". Claude reviews with the Cost Profile's review model, and Notchling says which model to use for code that model wrote itself. (Fixes #655)
