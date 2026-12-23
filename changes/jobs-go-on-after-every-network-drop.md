---
kind: fix
---
A delegated Claude Code job now goes on after every kind of network drop. Notchling reads the reason Claude Code gives instead of looking for known sentences, which missed "Connection dropped" and could miss others after an update. A session whose answer simply stopped arriving goes on too.
