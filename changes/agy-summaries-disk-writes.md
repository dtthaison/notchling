---
kind: fix
---
Reading Antigravity's session list no longer rewrites the copied database or its WAL index on every read. Copies now disable checkpointing on close, keep the WAL index in memory, cache parsed rows, child lists and step counts while the database is unchanged, and cap live-view recopies to once per second.
