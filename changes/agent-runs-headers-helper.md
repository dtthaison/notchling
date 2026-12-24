---
kind: fix
---

Notchling Agent now runs an MCP server's `headersHelper`, the command Claude Code uses to get a web server's headers, on every connection and again when a call is refused. `mcp import` keeps it and names the settings Notchling Agent doesn't use, and the consent card shows the command before you say yes. (Fixes #643)
