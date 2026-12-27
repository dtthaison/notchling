---
kind: fix
---
A reply to a Claude Code session that had ended now also goes in when Claude Code refuses to restart it (`claude respawn`): Notchling opens the session the way you would by hand, which wakes it, and types the message once. Resume and Send does the same. If the session still can't wake, the message says why in Claude Code's own words, without e-mail addresses, tokens or folder paths, instead of only "Claude Code didn't start it again". The activity log says `wake` or `untrusted` for such a try, and notes when the restart was refused.
