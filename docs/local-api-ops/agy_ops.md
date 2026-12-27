## `agy_ops.rs`

Milestone 5's Antigravity CLI ops (E6b): `agy acp` sessions run by the daemon over
[`notchling_engine::tools::agy`]. Built and switched off: while [`Acting`] is off every op that
starts `agy`, types into it or answers it answers `forbidden` with [`ACTING_OFF`]; the reads
work.

| Op | Tier | Acting | Args | Reply |
| --- | --- | --- | --- | --- |
| `agy.sessions` | agent | no | `{}` | `[{id: "agy:<id>", name, project, cwd, sinceMs, working}]` (the summaries copy, plus sessions started here the copy doesn't list yet) |
| `agy.state` | app | no | `{id}` | `{id, open, loading, loadError, working, title, folder, config, commands, permission, elsewhere, app?}` |
| `agy.conversation` | app | no | `{id, peek?}` | `{id, open, loading, loadError, working, conversation, truncated, omitted}`: the conversation the open runner holds (`transcript::model::Conversation` as JSON); not open, an empty one with `open: false`; one another `agy` holds (`elsewhere`), read from Antigravity's log with `elsewhere` set to what to say. A long one is its newest items within about 512 KB (`truncated: true`, `omitted` = how many older items were left out), since a reply is one 1 MiB line. `peek: true` doesn't count as use, so a list read every few seconds never keeps an idle process alive |
| `agy.open` | app | yes | `{id}` | `{id, loading: true}`: starts `agy acp` in the session's own folder and loads it; while another `agy` holds the session (a delegation) it starts nothing and answers `{id, loading: false, elsewhere}` ([`crate::agy_elsewhere`]) |
| `agy.send` | app | yes | `{id, text}` or `{draft_folder, text, draft?}` | with `id` (an existing session): `{id, sent: true, outboxId}` at once, the message saved in the Outbox; with `draft_folder`: `{id, sent: true}` after the session was started; the app adds its `draft` id, and then a slow start is waited for up to 3 minutes instead of 4 seconds. An agent's start (`session.start`) adds `check: true`, which answers `{checked: true}` and starts nothing, or `wait: true`, which waits as long as a draft does; both are refused on the sidecar channel, which has no folder. `model` and `effort` are set before the first message, and a session that doesn't take them is closed and fails |
| `agy.cancel` | app | yes | `{id}` | `{cancelled: true}`; a message still waiting for its session to load is taken back and never goes out by itself (its Outbox row stays, `unsure` with `why` `taken_back`) |
| `agy.set_option` | app | yes | `{id, option, value}` | `{requested: true}`: the session's own options only |
| `agy.permission` | app | yes | `{id, rpc_id, option_id?}` | `{outcome}`; no `option_id` cancels |
| `agy.sidecar.take` | agent | no | `{waitMs?}` | `{jobs: [{id, kind: "reply"\|"start", session?, model?, title?, text}]}`; waits at most 25 s; only `notchling agy-sidecar` (client `hook`) with Antigravity above it in the process tree; also marks the sidecar as running |
| `agy.sidecar.report` | agent | no | `{id, result: "delivered"\|"unconfirmed"\|"failed", session?, error?}` | `{accepted}`; true only for a job that was taken and not yet reported; same caller rule as take |
| `agy.hook` | agent | no | `{event: "pre-tool"\|"pre-invocation", input, waitMs?}` | `{output}`: the JSON `notchling agy-hook` prints, or null for nothing; same caller rule; null unless acting is on and the sidecar channel is chosen |
| `agy.sidecar.status` | app | no | `{}` | `{state: "no_app"\|"off"\|"partial"\|"on"\|"blocked", app, chosen, enabled, plugin, pluginCurrent, hooks, running, waiting}` |
| `agy.sidecar.setup` | app | no | `{action: "turn_on"\|"turn_off", confirm?}` | the status plus `{backups}`; `turn_on` needs `confirm: true` and the install switch, and writes Antigravity's `config.json` (one key), `hooks.json` and Notchling's own plugin folder; `turn_off` removes the hooks, the plugin folder and the one `enabled` key (with a backup) |

While the `sidecar` channel is chosen (setting `antigravityChannel`), `agy.send` (with `id`, through the Outbox, or with `draft_folder`, which also takes optional `model` and `title`) and the Outbox's delivery to an `agy:` row queue a job for the sidecar instead of running `agy acp`, and `agy.cancel` asks for a soft stop (`{cancelled: true, soft: true}`) that the next `PreInvocation` hook turns into a terminate. A job waits for the sidecar's report: a sidecar that is not polling (or whose process is gone) fails the send at once with words that say so, a job nobody takes in 100 s is withdrawn and fails, and a taken job without a report in 100 s is shown as unsure. `agy.sidecar.take` takes optional `max` (jobs per take; the sidecar asks for one). A job's id is the Outbox row's id and its try number, so a repeat of an attempt that was delivered or is unsure never sends twice, while Send Again is a new attempt. `agy.send` for a new conversation can take up to 200 s and its caller should wait longer. The folder of `draft_folder` is checked and then unused: a new conversation has no workspace folder. Hook prompts are ordinary prompts (`prompt.pending`, answered by `session.permission`) with the session id `agy:<conversation>`, so Chat, the notch and the phone show them like any other.

`id` is a row id, `agy:<session>`. A session's folder comes from the summaries copy or from the
session this daemon started, never from the caller; a draft's `draft_folder` is an absolute
folder that exists. One turn runs per session. `agy.send {id}` saves the message in the Outbox (like `session.send`) and answers at once; while a turn runs it waits its turn, in order, instead of failing "busy". It counts Sent only when `session/prompt` was written to the agent (not while the prompt waits behind a session load); a load that fails keeps it waiting with the error as its note, and a turn cut after it was written is `unsure`. While another `agy` holds the session (a delegation) the call is `failed` with what Chat says, before anything is saved. A draft's first message and `draft_folder` still start the session directly.

Events ([`crate::agy_sink`]): `session.changed {id, session, row, change, error?}` on `tools`
(as Codex's; chunks at most every 250 ms), and on `prompts` (app tier) `agy.permission.pending`
/ `agy.permission.resolved`, each also as `prompt.pending` / `prompt.resolved`, so the notch
shares one answered state with Chat. A pending permission is a `prompts.list` row too. Its id is
`agy-perm:<row id>:<rpc id>`. Nothing is answered by the daemon on its own; turning acting off
closes every session, which cancels what was waiting.
