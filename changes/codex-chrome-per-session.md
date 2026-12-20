---
kind: feature
---
Codex sessions take Chrome one at a time. The Use Chrome tick in New Session now applies to a Codex session (it starts from the Codex Uses Chrome setting), Chat shows the same Chrome state and Use Chrome menu item for a Codex session as for a Claude Code one, and `notchling session chrome <id> on|off` works on a Codex session after you confirm it on a card; it takes effect on the next turn, and the command says so. A session keeps its choice across a daemon restart. Antigravity still says it is not supported: `agy` has no flag for an MCP server on a single session.
