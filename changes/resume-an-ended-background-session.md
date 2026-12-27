---
kind: fix
---
`notchling session resume` now restarts a Claude Code background session that is stopped or done, the way a reply does (`claude respawn`), instead of answering "That session is still running." A session that really runs still gets that answer. When Claude Code won't restart it, the answer says why in Claude Code's own words, without e-mail addresses, tokens or folder paths; only a folder Claude Code has not trusted keeps its path.
