---
kind: fix
---

A delegated job's own build folder now has the tag file Cargo gives its folders. Tests that start a Notchling daemon pass there, and backup tools that know the tag skip the folder.
