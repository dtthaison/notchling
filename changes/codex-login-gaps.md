---
kind: fix
---
A delegated Codex run on another login no longer keeps that login closed to switches after it ends because of a process it left behind, and a Codex process that exits or can't be read while Notchling checks no longer closes every other run's login. Logins Codex moved away from stay protected across a restart only while a Codex process from before the move still runs.
