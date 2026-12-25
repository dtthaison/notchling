---
kind: fix
---

A session moved to another account keeps going when that account becomes the main one right after (Fixes #683). Move All reads the lane's own files at that moment, moves every session still going there to the main login, and says so before it changes anything when one can't move. A lane that still holds a session is never removed, and an ended session's record moves to the main login first.
