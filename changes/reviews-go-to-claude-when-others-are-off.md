---
kind: fix
---

When Codex and Antigravity are off, out of room or no longer offer the picked model, delegated reviews now go to a Claude account that is turned on for delegated work, instead of stopping with "no model for review". A review and a spec check use the Cost Profile's review model, or the other of Opus and Sonnet when that model also writes the code; final and secrets reviews try Opus first, but keep off the models the Cost Profile writes code and fixes with when another Claude model is there. Notchling says which model to use for code the picked one wrote itself. (Fixes #655)
