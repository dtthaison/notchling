---
kind: fix
---
Notchling and its background service use much less memory when you have many long sessions: they no longer keep every session they have read in memory twice. A session that was idle while you read many others still shows its background shells, tasks and counts, unless it is a very long one.
