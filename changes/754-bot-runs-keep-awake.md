---
kind: fix
---

- The Mac stays awake while a Notchling bot works, with any tool, and may sleep again as soon as that work ends. The work still doesn't show up as a session.
- A running eval can be stopped with `notchling checks eval stop <run>`. What it had measured is kept. (Fixes #754)
