---
kind: fix
---

Notchling Agent now knows that its commands have no network, says so when a command hangs or is refused, and knows which MCP servers it has, also after a session is reopened or its history is summarized. It no longer asks before commands that only list what npm, pnpm, yarn or bun installed (Fixes #642, Fixes #644).
