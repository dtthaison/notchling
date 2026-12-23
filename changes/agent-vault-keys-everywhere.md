---
kind: fix
---
Notchling Agent now uses a Vault key in terminal sessions, for the Auto mode reviewer and in the headers of MCP servers over HTTP, without ever holding the value itself. `-p` runs no longer stop after 30 minutes or refuse `--no-sandbox`.
