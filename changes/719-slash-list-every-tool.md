# Slash command list for every tool in Chat (#719)

Chat's `/` menu now asks the daemon's `session.commands` op off the main thread for every tool (Claude Code, Codex, Antigravity and Notchling Agent) instead of allowing only Claude Code.

- The `+` menu shows **Slash commands** for every tool, using the same popup layout, filtering, keyboard controls and click areas.
- Lists are cached per session and re-fetched when the session, working directory, daemon connection or tool change counter updates; late answers for a session that is no longer open are dropped.
- Picking a command follows its route: `message` commands send through `session.command` for tools that send by op, `compact` runs through `session.command` when available, and `terminal`, `option`, `app` (other than `chrome`) and unavailable `compact` routes show their notice before sending.
- Antigravity shows `"Commands appear once this session is open."` until the session sends its list, and holds unknown words once loaded.
- An older daemon without `session.commands` shows no list and no error.
- Closed the `command.slash` contract gaps for Codex, Antigravity and Notchling Agent and marked `command.slash` wired for all four tools.
