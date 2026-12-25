---
kind: fix
---

A command that Notchling Agent starts with a timeout such as 10 now gets 10 seconds, not 10 milliseconds: a value under 1,000 is read as seconds, and models with a small window are told so too. A command that runs out of time says which limit it had (Fixes #670).
