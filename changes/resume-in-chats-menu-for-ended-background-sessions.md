---
kind: fix
---
Chat's session menu now offers Resume for a Claude Code background session that is stopped or done, and restarts it. For a session that is still running, Resume stays greyed out and says so. `notchling sessions --json` marks the sessions that can be restarted this way with `jobOver`.
