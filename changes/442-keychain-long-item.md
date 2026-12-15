---
kind: fix
---
Switching a Claude Code account works again when MCP logins make its Keychain item just over 4000 bytes: the login goes to security single-quoted, so the quotes in it need no escaping, and the whole 4096-byte line is used.
