---
kind: fix
---

An agent whose turn was cut off because Notchling restarted or updated carries on by itself once Notchling is back (Settings > Keep Awake > Continue agents after a restart). A delegated Claude Code job no longer loses its result or its account limit when Notchling restarts or updates while it runs, and a job that starts at that moment is no longer ended. The Restart to Update button, the card for an agent's update and `notchling update status` say how many agents a restart would cut off. (#599)
