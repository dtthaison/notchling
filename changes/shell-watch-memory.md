---
kind: fix
---
Notchling's background process no longer keeps the whole conversation of every running session in memory to follow its background commands. It remembers open commands and reads only new lines as they arrive, using much less memory when sessions are busy.
