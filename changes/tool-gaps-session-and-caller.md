---
kind: fix
---
Notchling Agent is now covered by the New Session sheet conformance check. For `notchling delegate` (not Ask, cards or the vault), the caller is now the nearest tool in the process tree (Claude Code, Codex, Antigravity or Notchling Agent), using only that tool's own session variable (`CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `NOTCHLING_SESSION` or `NOTCHLING_AGENT_SESSION`) or its own fallback when unset, rejecting unknown session ids where sessions can be checked, and refusing to guess when variables conflict or an `agy` process is alive without one.
