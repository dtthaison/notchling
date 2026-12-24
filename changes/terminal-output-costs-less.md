---
kind: fix
---

A session started from Notchling costs less processor time once its terminal has printed more than 2 MB: Notchling keeps the newest 2 MB of output without moving all of it for every new piece.
