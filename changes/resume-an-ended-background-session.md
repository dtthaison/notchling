---
kind: fix
---
Resume now restarts a Claude Code background session that is stopped or done, in Chat's session menu and with `notchling session resume`, instead of saying it is still running. It never opens a conversation twice: a session that is open in a terminal, being moved or being woken by a message is left alone. When Notchling can't tell whether a session still runs, it says so, and when Claude Code won't restart one, the answer gives its reason without e-mail addresses, tokens or folder paths (a folder it has not trusted keeps its path). An agent that wants to resume a session you stopped has to ask you first. `notchling sessions --json` marks the sessions that can be restarted with `jobOver`, and those it can't tell about with `jobUnsure`.
