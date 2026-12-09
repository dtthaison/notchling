---
kind: fix
---
Reload Session now restarts a Claude Code background session that is waiting for your next message. Before, such a session counted as having a question open, so a reload from the session itself answered ok and then waited for ever.
