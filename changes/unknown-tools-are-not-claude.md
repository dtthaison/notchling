---
kind: fix
---

A session of a tool this version of Notchling doesn't know, sent by a machine with a newer one, could show up as a Claude Code session, with Claude's logo, account and commands, and Notchling could try to stop or answer it as one. Such a session is now left out of the notch, the Sidebar and search, is never moved or stopped, and asking about it says Notchling doesn't know which tool runs it. (Part of #476)
