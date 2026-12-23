## `daemon_wiring.rs` and `every_session.rs`

`sessions.list` is the one op `Ops` answers itself (agent tier, read only, no switch).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `sessions.list` | agent | `{tools?: "claude" \| "all"}` | a bare list of rows (`Agent`, camelCase; `atPrompt: true` is present only on a Claude Code row whose turn may be over though its group says working or needs input, because background tasks or subagents run or it asked in text, and means the job file alone cannot say a turn is running: the daemon decides from the transcript before it types a reply). No argument, `{}` and `"claude"` give Claude Code's rows exactly as before. `"all"` adds Codex and Antigravity rows after them and puts `tool` (`claude`, `codex`, `antigravity`) on every row; any other `tools` is `bad_request`. `partial: true` beside `ok` still means the first read had not landed |

On a cluster client node the list also holds other nodes' rows (`<node>/<id>`, `host`, `node {id, name, online}`) and, with `tools: "all"`, shell job rows (`shell:<job>`, `tool: "shell"`); their shapes are under "Remote sessions" in `cluster_ops.rs`.

A row has `folderGone: true` only when this Mac no longer has the session's `cwd` (the folder was deleted or moved; checked at most every 5 s per folder, never for a remote row); `notchling sessions --json` prints it, and `session.reply` and `session.new` answer "This session's folder is gone: <path>" for such a row. The phone's bridge leaves it out.

A row has `worktreePath` (the job state's) only when the session ran EnterWorktree; `git.*` ops and Chat's Details Panel read there instead of `cwd`, and the folder is a known one. The phone's bridge leaves it out.

Codex rows are the 30 newest top-level rollouts under `<codex>/sessions` of the last 14 days (every age under a fixture root), without child rollouts (a first `session_meta` with `parent_thread_id` or `thread_source: "subagent"`); ids `codex:<thread>`. Antigravity rows are the summaries copy's top-level conversations of the last 14 days; ids `agy:<conversation>`. Both are read only and need neither the bridge switch nor an app. Notchling Agent's rows (`notchling:<id>`) follow them. `notchling sessions` and the phone's bridge (`Sources::foreign_rows`) ask for them; the app's session source and every other client keep the default. `sessions.changed` still carries Claude Code's rows only. The phone keeps `agy` as `Session.tool` on the wire. The phone's Antigravity rows take their working flag and chat read only: from the session open here, one another `agy` holds, or its own log (newest 512 KB, as `agy.conversation`; the phone protocol has no `truncated` field).

### `sessions.others`

On topic `sessions`, data `{"rows": [...]}`: every Codex, Antigravity and Notchling Agent row of this Mac, each as `sessions.list {tools: "all"}` gives it, with `tool`. It is the whole list each time (an empty one when the last row left), sent when a row appears, leaves or changes; rows are matched by `id`, so their order alone sends nothing, and the `sinceMs` of a row that stays `working` is sent again only once it is 60 s past the one last sent. Rows of delegated jobs are left out. Nothing is sent when a client subscribes: subscribe, then `sessions.list {tools: "all"}` and keep its rows whose `tool` isn't `claude` or `shell` and that have no `node`.

The daemon keeps this list while it runs (`every_session/`). A tool is read again when something under its folder changed (no sooner than 2 s after its last read), 5 s after it while a row is `working` or `needsInput`, and every 30 s anyway. A folder that appeared or was replaced is read and watched within 2 s. Where the system sends no events for folders (Linux, Windows, or a watch that can't start) every tool is read every 5 s, and an asker reads a list older than 2 s itself, as before. A tool that can't be read keeps its last rows, is tried again every 2 s and gives them up after 30 s. The phone's list, a session op and a check that types into an idle session read a list older than 2 s again, as before.
