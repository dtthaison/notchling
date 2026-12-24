---
kind: fix
---
Notchling no longer stays locked out when its daemon stops answering. A daemon that closes every connection for half a minute now ends itself, and the app or the installed service starts a new one, more than once if it has to. While that happens Chat and Accounts say that Notchling is reconnecting instead of showing empty account lists. Connections the daemon closed without an answer are counted in `notchling status` and appear in the Activity with their reason.
