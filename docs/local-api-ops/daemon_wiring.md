## `daemon_wiring.rs` and `every_session.rs`

`sessions.list` is the one op `Ops` answers itself (agent tier, read only, no switch).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `sessions.list` | agent | `{tools?: "claude" \| "all"}` | a bare list of rows (`Agent`, camelCase; `atPrompt: true` is present only on a Claude Code row whose turn may be over though its group says working or needs input, because background tasks or subagents run or it asked in text, and means the job file alone cannot say a turn is running: the daemon decides from the transcript before it types a reply). No argument, `{}` and `"claude"` give Claude Code's rows exactly as before. `"all"` adds Codex and Antigravity rows after them and puts `tool` (`claude`, `codex`, `antigravity`) on every row; any other `tools` is `bad_request`. `partial: true` beside `ok` still means the first read had not landed |

On a cluster client node the list also holds other nodes' rows (`<node>/<id>`, `host`, `node {id, name, online}`) and, with `tools: "all"`, shell job rows (`shell:<job>`, `tool: "shell"`); their shapes are under "Remote sessions" in `cluster_ops.rs`.

A row has `folderGone: true` only when this Mac no longer has the session's `cwd` (the folder was deleted or moved; checked at most every 5 s per folder, never for a remote row); `notchling sessions --json` prints it, and `session.reply` and `session.new` answer "This session's folder is gone: <path>" for such a row. The phone's bridge leaves it out.

A row has `worktreePath` (the job state's) only when the session ran EnterWorktree; `git.*` ops and Chat's Details Panel read there instead of `cwd`, and the folder is a known one. The phone's bridge leaves it out.

Codex rows are the 30 newest top-level rollouts under `<codex>/sessions` of the last 14 days (every age under a fixture root), without child rollouts (a first `session_meta` with `parent_thread_id` or `thread_source: "subagent"`); ids `codex:<thread>`. Antigravity rows are the summaries copy's top-level conversations of the last 14 days; ids `agy:<conversation>`. Both are cached 2 s, read only and need neither the bridge switch nor an app. `notchling sessions` and the phone's bridge (`Sources::foreign_rows`) ask for them; the app's session source and every other client keep the default. The `sessions` topic's events still carry Claude Code's rows only. The phone keeps `agy` as `Session.tool` on the wire. The phone's Antigravity rows take their working flag and chat read only: from the session open here, one another `agy` holds, or its own log (newest 512 KB, as `agy.conversation`; the phone protocol has no `truncated` field).
