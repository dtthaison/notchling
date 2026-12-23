---
kind: fix
---

Retry no longer runs a command twice. A `!` command that takes longer than half a minute stays shown as running instead of "may be in", and Retry first looks for the earlier try in the session: if the message is already there, it is not sent again. A command that may have gone in is typed again only when the session is at rest and can no longer be running it.
