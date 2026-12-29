---
kind: fix
---
The daemon's background shell watcher now remembers each session's open shells and reads only newly appended transcript lines instead of keeping full parsed conversations in the shared cache, cutting its idle memory use on busy sessions.
