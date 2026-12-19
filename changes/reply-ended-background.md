---
kind: fix
---
A reply typed in Chat to a Claude Code background session that had ended now goes in: Notchling starts the session again the way Claude Code does (`claude respawn`) and then types the message, instead of typing into a session that was not running and, minutes or hours later, saying it may already be in the session. When Claude Code won't start it again, the message says so at once ("Couldn't wake the session: it had ended and Claude Code didn't start it again") and, after a few tries, offers Resume and Send.
