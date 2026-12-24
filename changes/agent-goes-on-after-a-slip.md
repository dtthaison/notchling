---
kind: fix
---

Notchling Agent goes on when a model's server slips once. It asks again after an empty answer, never sends a cut tool call back in a form the server can't read, and shortens the conversation when the server says that it is too long. When that doesn't help, it says why and what to do (Fixes #651).
