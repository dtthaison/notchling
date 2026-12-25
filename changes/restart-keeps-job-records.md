---
kind: fix
---
Work that runs while Notchling restarts is no longer lost silently. A Codex or Antigravity turn that ended because Notchling was killed now continues, like after an update, and one that still runs in its own process is left alone and says so in the list. A shell job that was cut off reads Interrupted instead of running forever, and the Update button and its card say how many shell jobs the restart stops. A delegated Claude Code job that ends while Notchling restarts waits a few seconds to report its end, its saved report is read even while account switching is off, and a job that died without any report is noted in the delegation log with an unknown result. (#599)
