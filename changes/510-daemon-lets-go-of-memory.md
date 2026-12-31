---
kind: fix
---

Notchling's background service uses less memory: saving the usage count needs less while it writes, the count is let go ten minutes after costs were last asked for, and delegation records are held once and read again only when they change. A saved usage count that can't be read is no longer written over, at start either.
