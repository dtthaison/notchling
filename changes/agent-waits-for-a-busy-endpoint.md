---
kind: fix
---

Notchling Agent waits for a model's server that is busy instead of ending the turn after a few seconds. It tries again for about a minute and a half, or for as long as the server asks up to about two minutes, says that it is waiting, and can be stopped at any time. When no money or quota is left, it still ends at once (Fixes #668).
