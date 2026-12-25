---
kind: feature
---

The phone's Visualize screen now works for Codex, Antigravity and Notchling Agent sessions, not only Claude Code: the flow timeline, diagrams, tool chart and web page come from the session's conversation. The token chart over time stays Claude Code only, because the other tools don't report tokens reply by reply. In a run of tool calls with no text between them only the first shows its time, and a very long Antigravity session is counted from its newest part. (Fixes #659)
