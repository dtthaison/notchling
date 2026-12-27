---
kind: feature
---

An agent can now open a session of any tool, not only Claude Code: Codex, Antigravity and Notchling Agent (preview) too. The card shows the tool, the folder, the model, the effort and the whole first message, and nothing starts before you allow it. It also says whether the tool asks you before it acts and whether it can use the network. An agent now asks before it removes a Codex session it started, because Codex deletes the conversation for good. From the command line it is `notchling session new <folder> --tool codex|agy|agent|claude --message <text>`. (Part of #718)
