---
kind: fix
---

Notchling's helper uses less of the processor while nothing happens. Antigravity's session list is copied only when it changed, refs of a repository are walked only when one changed, and the repository of a session at rest is looked at less often; coming back to the window looks at once.
