## `codex_ops.rs`

Milestone 5's Codex ops (E6a): `codex.send`, `codex.stop`, `codex.delete` and `codex.chrome` over the engine's
[`CodexRuns`]. App tier, recorded by the server like every app-tier op, and refused with
[`ACTING_OFF`] while the `acting` switch is off: every one of them starts `codex` or sends it a
signal.

| Op | Args | Reply |
| --- | --- | --- |
| `codex.send` | `{id \| draft_folder, text, model?, effort?, draft?, start?, account?}` | with `id` (an existing session): `{"id": "codex:<session>", "session", "state": "queued", "waiting": <position>, "outboxId"}` at once, the message saved in the Outbox; with `draft_folder` (a new session): `{"id": "codex:<session>", "session", "state": "started"}`, or `{"state": "starting", "draft", "start"?, "pid"?}` for a session Codex hasn't named within 4.5 s. An agent's start (`session.start`) adds `check: true`, which answers `{"checked": true, "network"}` (`network`: may its commands use the network, the `codexNetwork` setting) and starts nothing, or `wait: true`, which waits up to 3 minutes for the id |
| `codex.stop` | `{id}` | `{"stopped": bool}`: SIGINT to the running turn; false when none runs |
| `codex.chrome` | `{id, on}` | `{"id": "codex:<session>", "on": bool, "applies": "next_turn"}`: Chrome on or off for that session from its next turn (the turn's `codex exec` gets, or leaves out, the Chrome DevTools MCP server); the choice is saved in `<data>/daemon/codex-chrome.json`, survives a daemon restart and beats the `codexUseChrome` setting for that session. `codex.send` takes the same choice as `chrome: bool` for a new session. `session.browse` reaches it for a Codex session, on a card; Antigravity has no adapter (`bad_request`, reason `not_yet`) |
| `codex.delete` | `{id}` | `{"deleted": true}`: stops the turn, drops what waits, runs `codex delete --force`; `{"deleted": false, "state": "deleting"}` when that takes over 4.5 s |

`codex.send {id}` saves the message in the Outbox like `session.send` and answers at once. The session's postman starts the turn when the session is idle (`Waits for the current turn` otherwise, in order) and counts the message Sent only when the process was started with the prompt; one cut after it started, by acting going off or because Notchling stopped a start that took over 3 minutes, is `unsure` ("May already be in"), and one that could not start waits. Its options (`model`, `effort`) are checked again when it is delivered. A draft's first message and `draft_folder` still start the session directly and are not an Outbox row; later messages are. `codex.send` is refused with `forbidden` while `acting` is off, as before; messages already saved wait.

`id` is a row id (`codex:<session>`). `draft_folder` starts a new session in that folder and
the reply comes once `thread.started` names it, or `starting` if that takes over 4.5 s (a call
is given up at 5 s); `draft` (`codex-new:<uuid>`) is the app's row for it, echoed in the late
events below. `start` (up to 80 bytes) is the app's own id for this one start, so the end of an
earlier start of the same draft is never taken for a later one's: the `starting` reply and the
late events (`named`, `not_started`) carry it back, and the reply then has `pid`, the daemon that
runs the start. Without `start` the reply and the events are as before. Events, on topic `tools`: `codex.turn {id, session, state: started | queued |
ended | failed, waiting?, error?}` and `session.changed {id, session, row}` ([`topics`]; only the
app's copy of `row` has `account`, see `sessions.others` in `daemon_wiring.md`); the ends of the jobs that outlast a reply are in `codex_slow.rs`.

What a caller may name is narrow, since whoever holds the app tier for a moment shouldn't be
able to point a sandboxed-but-writable agent anywhere or pass Codex options:

- a session must have a rollout under the Codex home (`delete` and `send` to a session that
  isn't running), and runs in the folder the rollout records, which must still exist;
- `draft_folder` is an absolute path to an existing folder that is neither `/` nor the home
  folder (the workspace-write sandbox makes the folder writable);
- `account` (only with `draft_folder`, never with `id`) is `"acct-…"` (an opaque saved Codex
  account id), `"active"` or absent. A non-active `"acct-…"` checks what a move checks (saved,
  signed in, same Organization as the folder when the folder is assigned, separate accounts
  supported) and runs the first turn on that account without switching the active login. A pending
  start marker is written before Codex spawns; as soon as Codex emits `thread.started`, the
  session's account record is written atomically and the marker is cleared before `TurnEvent::Started`,
  before the reply, and before `named`. If the record cannot be written, the turn is interrupted
  and killed immediately, no `started` event or rollout sync runs for it, and the marker stays so
  the session cannot later run on another account. A duplicate start for the same `draft` while
  it is still starting is refused;
- `model` is a slug (letters, digits, `.`, `_`, `-`), `effort` a word, and an effort the
  model's cache entry doesn't list is refused; nothing else reaches Codex's command line, and a
  prompt that starts with `-` follows a `--`;
- a prompt is at most 100 KB, and at most eight turns run at once.
