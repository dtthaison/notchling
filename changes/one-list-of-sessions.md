---
kind: fix
---
Notchling uses less processor time while Codex, Antigravity and Notchling Agent sessions are quiet. The background service now keeps one list of them and reads a tool again only when its files change, while a session is working, or as a check every half minute, instead of reading everything every couple of seconds.
