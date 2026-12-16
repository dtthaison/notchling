# Local API ops: wire shapes

What each `notchling daemon` op takes and returns, tier by tier. Moved from the module docs of `crates/notchlingd/src/*_ops.rs` when the code lost its comments; the serde types next to each module are the final word. The socket, framing and tiers are in [docs/notes/daemon.md](notes/daemon.md) and [decision 0007](decisions/0007-local-api-tiers.md).

## `accounts_ops.rs`

Milestone 6's Claude Code accounts and lanes (E8a) as daemon ops, over
`notchling_engine::accounts::claude` and `notchling_engine::lanes`. Built and switched off:
while `accounts` is off every op but the two list reads answers `forbidden` with
[`ACCOUNTS_OFF`], and nothing reads the Keychain, a token or the network, or writes a file.
The two reads then use the daemon's own data only (the saved accounts list, a document in
`notchling.db` or, until a save moves it in, `<data>/daemon/accounts.json`; and `lanes.json`),
and write nothing, not even a database.
Besides the check at the top of [`AccountsOps::call`], the store's Keychain runner and HTTP
client are gated on the switch too ([`GatedSecurity`], [`GatedHttp`]), so a path that forgot
the check still reaches nothing.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `accounts.list` | app | `{sync?: bool}` | `{on, active, accounts: [{id, email, plan, needsLogin, lane}]}`; `sync` reads the live login first (switch on) |
| `accounts.switch` | app | `{id, laneTo?, lane?, before?, plain?}` | as `accounts.list`; an account in a lane swaps with the main login (the lane takes `laneTo`, else the main login's account, else the first signed-in account that no lane holds) and the reply adds `laneMoved: {lane, from, to}` and `lanes`. A consented swap sends `laneTo` with `lane` (the lane's name) and `before` (the main login's account, or null), and is refused as stale under the lock if the lane or the main login changed. A consented plain switch sends `plain: true` and is refused if the account has entered a lane since |
| `accounts.add.begin` | app | `{}` | `{login, url}`: open `url` in the browser |
| `accounts.add.finish` | app | `{login, cancel?: bool}` | `{login, state: "waiting" \| "added" \| "failed" \| "cancelled", account?, error?}`, after up to 4 s |
| `accounts.remove` | app | `{id}` | as `accounts.list` |
| `accounts.move_all` | app | `{target: id \| null, dryRun?: bool}` | dry run `{plan: {jobs, closeLane, switchMain, signedOut}}`; else `{closedLane, switchedTo, moved, errors}` |
| `accounts.result` | app | `{ticket}` | the op's own reply, after up to 4 s; `{state: "working", ticket}` while it still runs |
| `lanes.list` | app | `{}` | `{lanes: [{name, path, accountID, email, folder, startCommand}]}` |
| `lanes.create` | app | `{account}` | `{lane}` |
| `lanes.remove` | app | `{name}` | `{removed: bool}` |
| `lanes.switch` | app | `{name, account}` | `{lane}` |
| `lanes.restart_service` | app | `{name}` | `{restarted: true, lane}` |

Every op that reads the Keychain or the network (`accounts.list {sync}`, switch, remove, Move
All, the lane ops) runs on its own thread ([`crate::accounts_late`]): one that takes more than
4.5 s answers `{state: "working", ticket, op}` (a sync answers the list as last read, with
`syncing: true`), and its reply comes from `accounts.result` and as `accounts.done`.

A refusal by the store (an account in a lane, no saved login, a Keychain error) is `failed` with
words for the user. After a change the list goes out on `accounts` as `accounts.changed`; a
sign-in's end as `accounts.add.ended`. Move All stops and resumes lane sessions too, so with any
to move it needs `acting` on as well.

## `acting_ops.rs`

Milestone 3's ops: acting on sessions (E3b, E4), the `acting` switch, the prompts a hook holds and the
hook's request. Built and switched off: while [`Acting`] is off every acting op answers
`forbidden` with [`ACTING_OFF`], nothing is typed, and `hook.request` passes.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `session.reply` | app | `{id, text, clear_box?: bool}` | `{"sent": true}`, or the queued shape `{"sent": true, "state": "queued", "waiting": <position>, "outboxId"}`; it saves an Outbox row and waits up to 50 s (below) |
| `session.unsay` | agent, acts | see [`outbox_ops.rs`](#outbox_opsrs) | |
| `session.send`, `outbox.*` | app | see [`outbox_ops.rs`](#outbox_opsrs) | |
| `session.held.discard` | app | `{id}` | `{"discarded": true}` when it removed any message waiting in the session's Outbox, `{"discarded": false}` when none waited; kept for older clients, it is `outbox.discard` of that session |
| `session.answer` | app | `{id, answers: [[n...] or "text"], question?: {items}}` | `{"answered": "hook" or "terminal", "promptId"?}` |
| `session.permission` | app | `{id, decision: "allow"/"deny"/"always", message?}` | `{"decided": decision, "promptId"}` |
| `session.permission` (no hook) | app | `{id: <row id>, decision, expect: {tool, summary}}` | `{"decided": decision, "answered": "terminal"}` |
| `agent.permission` | app | `{id: "notchling:<id>", rpcId?, optionId?, reason?}` | `{outcome, promptId}`; answers a Notchling Agent permission prompt with one of its options (`allow_once`, `allow_session`, `allow_always` or `reject_once`); no `optionId` cancels. `rpcId` defaults to the session's one pending prompt; a second answer is `bad_request` "Already answered" |
| `session.interrupt` | app | `{id}` | `{"sent": true}`; for a Notchling Agent row (`notchling:<id>`) the daemon sends `session/cancel` to its host and answers `bad_request` reason `usage` when the session isn't hosted or isn't working |
| `session.take_back` | app | `{id}` | `{"taken": bool}` |
| `session.stop`, `.remove`, `.new`, `.move`, `.command`, `folder.trust` | app | see [`crate::control_ops`] | |
| `agent.state` | app (quiet) | `{id: "notchling:<id>"}` | `{id, open, working, options}`: whether the daemon hosts the session, whether a turn runs, and the host's config options (`[{id, name, type, currentValue, options}]`); not hosted gives `open: false`, `working: false` and no options. Anything but a `notchling:` row is `bad_request`. |
| `agent.trust` | app | `{folder}` | `{folder, trusted: true, already}`: puts the folder on Notchling Agent's trusted list (`trusted-folders.json` in the agent home), so its instructions, skills, MCP servers and saved rules load. The New Session sheet's Trust Folder button calls it. An agent is refused (`app_only`); it needs the Acting switch on; a relative path, a missing folder or the root is `bad_request`. |
| `agent.set_option` | app | `{id: "notchling:<id>", config: "model"\|"mode"\|"effort", value}` | `{id, config, value, applied, saved}`: on a session the daemon hosts, sends ACP `session/set_config_option` (`applied: true`); on one it does not host, appends a `config` line to the transcript, which the next open applies (`saved: true`), after checking the model against the endpoint's list; a host that closes while the change waits gets the saved path once it is gone, and a change the host refused or never answered is `failed` and is not saved. The mode is `plan`, `ask` or `edits`: `full` is `bad_request` reason `bad_value`. A model the host or the endpoint does not list, an effort the agent does not know, a session that runs somewhere else (`usage`) and a missing session (`no_session`) are refused and change nothing. `forbidden` reason `switch_off` while the acting switch is off, also when it goes off while the change waits. Anything but a `notchling:` row is `bad_request`. |
| `settings.set_acting` | app | `{on: bool}` | `{"acting": bool}` |
| `prompts.list` | app | `{}` | `[prompt...]` |
| `settings.get_acting` | agent | `{}` | `{"acting": bool}` |
| `session.question` | agent (a held prompt), app (the screen) | `{id}` | `{"promptId", "items"}` for a held question; else, for the app with acting on, the job's screen read (`{"id": "screen:…", "items"}`, `{"items": []}` when no question shows) |
| `session.shell_output` | app (acting on) | `{id, command}` | `{"lines": [string]}`: what the running shell command `command` (a Claude Code `!` row) has drawn under its echo on the job's terminal, read through an attach that types nothing; `[]` when the job isn't working (judged from its own files, not the cached list), the command isn't on the screen or it printed nothing yet; `"busy": true` is added when a reply or interrupt holds the job's typing lock and the read was skipped. A quiet read (not in the audit) |
| `session.dialog` | app (acting on) | `{id}` | `{"dialog": {title, body: [string], options: [{number, label, selected}]} or null}`: the numbered dialog the job's terminal shows (such as `/model` asking "Switch model?"), read through an attach that types nothing; `null` when none shows; `"busy": true` is added (with `null`) when a reply or interrupt holds the job's typing lock and the read was skipped. A quiet read (not in the audit) |
| `session.dialog_pick` | app (acting on) | `{id, title, number (1 to 9), label}` | `{"answered": "terminal", "number"}`: presses the option `number` of the dialog the terminal shows, only if it still shows that `title` and an option with that `number` and `label` (else the reply fails and nothing is typed). Never answers for the user: the app sends it when the user clicks an option |
| `session.dialog_dismiss` | app (acting on) | `{id}` | `{"dismissed": true}`: under the session's lock, refuses unless the job's live status is `waiting` or `idle` (Esc on a working session could stop its turn), then looks once at the screen after attaching for a dialog Claude Code drew (a question, a permission, a numbered dialog, a dialog marker such as `Esc to cancel`, or a hint row offering Esc under a rule or a `❯` row), reads the live status again, sends Esc and waits for that dialog to go or change. With no dialog open the reply fails at once ("isn't open in the session any more"), with no wait and nothing typed. The app sends it when the user clicks Dismiss on a dialog card or on a row that waits for a dialog; never automatic |
| `session.chrome` | app | `{id, ack?}` | `{offered, task, detected}`: whether Chrome can be turned on for this Claude Code session (a job on this Mac, no shell row), the task `session.command` `/chrome` started (`phase`: `waiting`, `working`, `done`, `needs_you` or `cancelled`, with `why`, `step`, `result` or `need`, plus `on` and `since_ms`) or `null`, and what the job's own files say (`detected.on`, `basis`: `flag`, `default` or `unknown`). `ack: true` clears a finished task after it was read. A quiet read (not in the audit) |
| `session.reload` | agent (only its own session, and always after the turn), app | `{id, afterTurn?, cancel?}`; `id` may be `self` for an agent | `{offered, kind, rev, task}` (as `session.reload.state`); starts a reload of a Claude Code job on this Mac: the daemon waits for the turn to end (an app call without `afterTurn` is refused with `need: busy` while a turn runs), for an open question and for background tasks (`inFlight.tasks > 0`), then restarts the job with `claude respawn`, the same start flags, folder, model and account, the permission mode as the session has it now, and queued replies still in the outbox. One task per session, one worker per task: a call while a task is `waiting` or `working` answers that task and starts nothing. It never waits for the restart: a call from the session itself would block its own turn. `cancel: true` asks a `waiting` task to stop (`cancelling: true`; the worker then writes `cancelled`), is refused with "Already restarting" once the task is `working`, and answers a finished or missing task as it is. A terminal session the user owns (`kind: terminal`) is refused with the command to run there; a session on another machine is refused. Behind the acting switch |
| `session.reload.state` | app | `{id, ack?, rev?}` or `{all: true}` | `{offered, kind, rev, task}`: `kind` is `job`, `terminal`, `remote` or `other`, `offered` is true for a job, `task` is `null` or `{phase: waiting (by: {why: turn, dialog or tasks, count?}), working (step), done (result, session? when Claude Code gave the conversation a new id), needs_you (need: {need: busy, by} or tasks_unknown or failed, text}), cancelled; after_turn, since_ms, cancelling?}`. Only the task's worker writes `done`, `needs_you` and `cancelled` (a worker that dies writes `needs_you`); a finished task is kept until `ack: true` (with the `rev` it was read at, the app's way, only that version is cleared; without `rev`, any finished task, for older callers), or a new start. `rev` grows with every change, across daemon restarts too. `{all: true}` answers `{boot, rev, tasks: [{id, rev, task}]}`; `boot` names the daemon run, so a client knows to forget the revs of an earlier one. Every change is pushed as `reload.changed {id, rev, task}` on its own topic `reloads` (app tier; `task: null` once acked), never on `prompts`. A quiet read (not in the audit) |
| `hook.request` | agent, `client: "hook"` only, from a process a Claude Code session started | `{event, waitMs?}` | a decision (`prompts`) |

An `id` is a row id from `sessions.list`. A held prompt is answered by its own id from
`prompt.pending` only (`session.permission` and `session.answer` when the id is a prompt's,
else they type into the row's dialog), never found from a row: a prompt is the one the app showed.
A typing failure (a dialog open, the question gone) is code `failed`.

`session.permission` with a row id and `expect` answers a background job's permission dialog

A Notchling Agent (`notchling:<id>`) permission request is a `prompt.pending` with `tool: "notchling"`, `id: "notchling-perm:notchling:<id>:<rpcId>"`, `rpcId`, `title`, `detail`, `diff` and `options: [{id, name, kind}]`, and ends with `prompt.resolved {id, outcome, by}` (`by` is `app`, `timeout` or `stopped`; a timeout rejects). `session.permission` takes its prompt id or the row id, with `decision` `allow`, `deny` or `always` mapped to the host's `allow_once` (or `allow_session` when there is none), `reject_once` or `allow_always` option; a prompt id or `rpcId` that is no longer the pending prompt is `Already answered`; `session.question`, `session.answer` and the agent-tier `session.choose` read and answer a host's `_notchling/ask` through its Ask card (an Ask row whose session is the Notchling row, asker `main`; answering calls the host, and the row is `gone` when the turn ends). `prompts.list` lists these prompts; the phone bridge and the cluster forward do not carry them, so the phone shows the row view-only. The Ask card of a Notchling session stays on this Mac like a shell-stuck card: it is not sent to phones or cluster mirrors (a mirror also drops one a peer sends), and neither a phone nor another machine can answer or dismiss it, by its plain or its machine-qualified id. An Ask row's key is `notchling-ask:{counter}:{rpcId}` (the session is the row's own), and the counter starts from the clock at each daemon start, so two sessions, a resumed one, or a restart never share a row. `agent.permission` is an acting op: it is refused while the acting switch is off.
that no hook holds (the app read it from the job's state, "approve Bash: ls"): it attaches,
reads the dialog off the screen and types nothing unless it is a permission dialog asking about
`expect` (the same tool, the summary's text in it, compared without whitespace and with an
elided summary matched piece by piece) with an option for the decision; then it presses that
option's digit only (Allow "Yes", Always the "don't ask again" one, Deny the "No" one) and
waits for the dialog to go. Never Enter, Esc or Ctrl+C. A deny message isn't taken there.

The hook is who its process is, never what it says: see [`crate::hook_ops`].

### `session.reply` on the Outbox

`session.reply` is kept for the cluster (it forwards a remote session's reply to the owner node), older apps and agents. It does what `session.send` does (below), then waits up to 50 s (`REPLY_WAIT_MS`, under the app's 60 s call timeout) for the saved message to settle, and answers:

- `{"sent": true}` once the message is Sent (the transcript shows the model took it, or for Codex and Antigravity the turn went out).
- `{"sent": true, "state": "queued", "waiting": <position>, "outboxId": "<id>"}` at once when the message reaches Claude Code's own queue (`in_queue`), and at 50 s when it is still queued, waiting or sending. The message stays in the Outbox and goes in when its turn comes; nothing is typed twice.
- `{"sent": false, "state": "retrying", "tries": <n>, "outboxId": "<id>"}` at 50 s when a try has already failed and the message is waiting to be tried again (`waiting` with why `retry`), and whenever a try ended with the Enter pressed and the text left in the input box while the message is still to go (`waiting` for any reason, or `sending` the next try). Nothing was proven sent. The message stays in the Outbox and is tried again on its backoff (at most 3 times after an ignored Enter, then it is `unsure`); the caller should not send it a second time. A late line in the transcript turns it Sent without typing it again.
- `failed` when the message needs the person. The saved message is removed first, because the caller puts the text back in its reply box. A message that found other text in the session's input box (`box`) is `failed` "The session's input box holds other text, so the message wasn't sent." with `err.data` `{"why": "not_cleared", "box"?: "<the text>"}` (`box` is what the input box holds, cut at 1000 characters, left out when it can't be read; it goes to the caller only, never to the audit log, an event or `reply-screen.txt`). A message that may already be in the session (`unsure`) is `failed` "It may already be in the session. Check the session before sending it again." (it does not say the message wasn't sent, because sending it again could type it twice) A stopped session is `failed` "The session is stopped." and one that is gone "No such session."
- `failed` "The message was removed." when something else removed the message while the call waited (Remove, Drop, Discard or the session being removed). It is never answered `sent`.

A message saved by `session.reply` is never joined into another row and never carries another (the caller waits for that row's own outcome), so it is typed as its own message.

Whatever `session.send` refuses, `session.reply` refuses the same way, before anything is saved. `clear_box` is `true`, `false` or absent; anything else is `bad_request`. An agent's reply also writes its `session.reply` event before the message is saved.

What may be cleared. A box that holds the whole message, or the whole or a start or an end (at least 10 letters and digits) of a text this daemon tried to put in that session and did not see go out (the last five per session, 12 hours, in memory), is cleared with the reply's usual keys (Ctrl+E, Ctrl+U, Backspace per line; never Ctrl+K, Esc or Ctrl+C) and the new message goes on. Any other text is never typed over. `clear_box: true` (on `session.send` or `session.reply`, or `outbox.resend {clear_box: true}` for a message already saved) clears the box with those keys whatever it holds, checks that it is empty (a box that does not empty, or that a person typed into meanwhile, is `box` again, with nothing pasted and no Enter) and then types and sends as usual. A folded paste (`[Pasted text #N +M lines]`) is only ever cleared that way. The error's `data` is a general, additive part of the wire: `{"code", "message", "data"?}`.

## `events.subscribe` scoped topics and the session reads

Phase 2 of the [design](superpowers/specs/2026-11-21-agents-first-design.md): an agent follows its own events instead of polling, and reads its own session's data. No consent class: every op here is a read.

**Scoped topics.** `events.subscribe` takes three more topics, `mine.consents`, `mine.asks` and `mine.inbox`. The hub (`local-api/src/hub.rs`) delivers an event on a scoped topic only to a subscriber whose verified session owns it; `ServerHandle::publish_to(owner, topic, event, data)` is the only way to send one, and `publish` never reaches a scoped subscriber. A caller with no verified session (`verified: false`, or no session id) that asks for a scoped topic is refused with `forbidden`, reason `no_session`, and nothing is subscribed; asking for the public topics (`settings`) alone works for every agent. `mine.jobs` and `mine.sessions` are reserved: asking for one is `bad_request` with data `{reason: "not_yet", phase: 5 or 4}`.

| Topic | Event | Data |
| --- | --- | --- |
| `mine.consents` | `consent.changed` | `{request, state}`: the request as the `consent_ops.rs` view and its state, on every step (asked, opened, allowed, applied and the rest) |
| `mine.asks` | `ask.changed` | `{row, state}`: the question's row without the answer's waiter flag |
| `mine.asks` | `ask.removed` | `{id, state: "removed"}` |
| `mine.inbox` | `inbox.changed` | `{item, state}`: this session's Inbox item as `inbox.mine` shows it (`blocking`, `waitingSince`, `waiter`, `outcome`, `place`), on every change |
| `mine.work` | `work.changed` | `{item, state, shown}`: an item this session proposed, by id, never its words (a session that asks for it needs the `bots` ops; `work` is the app's own topic and carries `{id, rev, item}`) |

The public events of the `settings` topic are `settings.changed` and `settings.switch`. `notchling watch` (`watch_cli.rs`) maps `--topic mine.consents`, `mine.asks`, `mine.inbox`, `settings.changed` and `settings.switch` to them (`--topic inbox` is the CLI's short name for `mine.inbox`: it is turned into `mine.inbox` before anything is sent, so only this session's own items arrive and the app-only `inbox` topic is never asked for; a client that subscribes to `inbox` itself is still refused as an agent) and prints one JSON line per event (the wire event). With no `--topic` and no `--until` it asks for all five and, when the daemon refuses the scoped ones (a shell, not a session), falls back to the two public ones. `--until <state>` ends on the first event whose `data.state` equals it (`applied` for a consent request); only `mine.consents`, `mine.asks` and `mine.inbox` events carry a state, so `--until` never falls back to the public topics (a shell gets `no_session`, exit 4), `--until` with only `settings.*` topics is a usage error (exit 2) and so is an empty state. `--count <n>` ends after n events; `--timeout <seconds>` ends with exit 124 (a value too large to count is no timeout). Exit 0 on `--until` or `--count`; a dropped connection is retried like `notchling ask` does, within the timeout, and only while the daemon is not running: any other failure on the way back (a refused topic, an old daemon) ends the watch with that error, and no connection is opened after the timeout.

**The session reads.** All agent tier, `OpSpec::AGENT_READ`, answered for the caller's own verified session only. A caller with no verified session (a shell, an unverified peer) gets an empty reply with `reason: "no_session"`, never another session's rows and never data mapped to a default session.

| Op | Args | Reply |
| --- | --- | --- |
| `outbox.mine` | `{receipts?: bool}` | `{rows, others: {messages, sessions}}`: the session's queued messages as `outbox.list` shows them (text included); with `receipts: true` each row is `{id, state, tries, queuedMs, updatedMs, via, why?}` and never the text. Other sessions' messages are counted in `others`, never listed. |
| `activity.mine` | `{event_kinds?, since?, limit?, kinds?}` | `{rows, truncated}` as `activity.list` shows them, only events that belong to the session (`session` is its id, or `session` is empty and the actor is its id) and only kinds whose `agents_read` is `Own`. `session` and `groups` in the args are ignored; `event_kinds` can only narrow. |
| `prompts.mine` | `{}` | `{rows}`: the session's pending prompts (permission and question), as `prompts.list` shows them; the Antigravity sidecar's too. Never an answer. |

| Command | Op | Notes |
| --- | --- | --- |
| `notchling outbox [--json]` | `outbox.mine` | One line per message: `id  state  first line`, then the count of other sessions' messages. |
| `notchling receipts [--json]` | `outbox.mine` with `receipts`, `activity.mine` with `session.outbox` | `id  state  why` for each queued message, then `time  event  result` for each delivered one (the session's `session.outbox` events, `events` in `--json`); `Nothing.` when both are empty. Other sessions' counts are `notchling outbox` only. |
| `notchling activity [--kind <event>]... [--since <ms>] [--limit <n>] [--json]` | `activity.mine` | `time  event  result`. |
| `notchling prompts [--json]` | `prompts.mine` | `id  kind  summary`. |
| `notchling watch [--topic <t>]... [--until <state>] [--count <n>] [--timeout <seconds>] [--json]` | `events.subscribe` | As above. |

## `activity_ops.rs`

What Settings > Activity shows: `activity.list`, over `notchling_engine::activity`. App tier, read only,
no switch, `OpSpec::APP_QUIET` (a success is not recorded; the page asks only on open and on Refresh). It
reads the Activity store (`daemon/events.db`), where the daemon wrote every event, and answers rows, newest
first. The first start after the upgrade imports the old `audit.jsonl`, `remote-log.jsonl` and
`account-log.json` once (rows marked `legacy`).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `activity.list` | app | `{kinds?, groups?, event_kinds?, session?, before_seq?, since?, limit?}` | `{rows: [{time_ms, source, kind, op, who, result, detail?, event, group, title, outcome, refs, seq, spooled, audit_n?, op_id?}], truncated}` |
| `log.verify` | app | `{n?}` | the Audit's state; with `n`, also `{line: {n, sealed, seal_ok, kind, outcome, ts, f}}` for that line |

- `kinds` is a list of `refused`, `failed`, `acted`, `setting`, `inbox` and `account_switch` (none or
  empty means all; any other name is `bad_request`). `groups` and `event_kinds` narrow to registry groups
  and event kinds, `session` to one session's rows, `before_seq` pages back, `since` is a time in
  milliseconds: only rows after it. `limit` is 200 by default and 1 to 1000.
- `source` is `audit` (the event is also a sealed Audit line, `audit_n` is its number), `legacy` (imported
  from the old files) or `activity` (the store only). `event` is the registry kind, `group` its group, `title`
  its title, `outcome` one of the registry's outcomes, `refs` the session, folder, account and device ids the
  event names, `seq` its place in the store and `spooled` is true for an event a client recorded while the
  daemon was down (the column is there; the app's spool arrives in Phase 5). `kind`, `op`, `who` and `result` keep the shape Activity had before, so an old app still
  reads them.
- `who` is `app` for an app-tier row, else the peer's executable name (`curl`, `claude`, `unknown`), or the
  phone's name for a device id the app knows. `result` is the event's `result` or `action` field, else its
  outcome. `detail` is the secret names of a vault use, a setting's key, a switch's name or an
  `api.refused` reason: names only, cut to 120 characters.
- `log.verify {n}` reads the one Audit line `n`, checks its seal and returns its `kind`, `outcome`, `ts` and
  fields. The page's Check Against the Audit Log compares `event`, `outcome` and `time_ms` of the row with
  them and needs `seal_ok`.
- Never in a row: message text, a typed text, an address, a free-text error, an inbox item id or a secret's
  value (a secret's name is shown). The reply stays under 900 KB: rows are dropped from the old end and
  `truncated` says so.

### Quiet ops

An app-tier call is recorded as an event (Audit and Activity) unless its spec is `OpSpec::APP_QUIET` and it succeeded.
These read-only polls are quiet: `awake.state`, `bridge.status`, `bridge.devices`, `bridge.tunnel.status`,
`accounts.list`, `lanes.list`, `providers.list`, `providers.usage`, `limits.status`, `limits.usage`,
`git.status`, `git.diff`, `git.branch_diff_stat`, `git.branch_diff_file`, `git.branches`, `git.worktrees`, `git.branch_list`, `activity.list`, `catalog.roles`, `codex.children` and `versions.workers`. A call to `accounts.list` or `providers.list` with
`sync: true`, or to `providers.usage` or `limits.usage` with `refresh: true`, reads Keychain and the network,
so it is logged. Failures and refusals of a quiet op are logged too. No op that acts, writes or touches the
vault is quiet.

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
| `agy.send` | app | yes | `{id, text}` or `{draft_folder, text}` | with `id` (an existing session): `{id, sent: true, outboxId}` at once, the message saved in the Outbox; with `draft_folder`: `{id, sent: true}` after the session was started |
| `agy.cancel` | app | yes | `{id}` | `{cancelled: true}` |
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

## `ask_ops.rs`

Ask ([design](superpowers/specs/2026-11-16-ask-design.md), [decision](decisions/0022-ask.md), [note](notes/ask.md)): an agent saves a question in the daemon's `asks` table with `notchling ask`, the person answers on a card, and the answer goes to the command that waits. Served by `AskOps` (`ask_ops.rs`, `ask_main.rs`, `ask_waiters.rs`). `ask.open`, `ask.answer` and `ask.dismiss` are refused with `forbidden` and [`ACTING_OFF`] while the `acting` switch is off; `ask.wait`, `ask.mine` and `ask.list` are not, and open questions keep waiting while it is off.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `ask.open` | agent | `{question, key, choices?: [text, ...], mainMayAnswer?: bool, wait?: bool, deadlineMs?}` | `{"id", "state": "open"}`; the id is `q` and 32 hex characters |
| `ask.wait` | agent, the asking process only | `{id, waitMs?}` | `{"state": "open"}`, `{"state": "answered", "answer", "choice"?, "by"?}`, or `{"state": "dismissed"}`, `{"state": "expired"}`, `{"state": "gone"}` |
| `ask.mine` | agent | `{waitMs?}` | `[row, ...]`: the open questions the caller's session's main session may answer, without their answers |
| `ask.answer` | agent and app | `{id, choice?: n, text?}`, one of the two | `{"answered": true}`, or `{"answered": false, "state", "by"?}` when the question is no longer open or another answer was taken first |
| `ask.dismiss` | app | `{id}` | `{"dismissed": true}`, or `{"dismissed": false, "state", "by"?}` |
| `ask.list` | app | `{session?}` | `[row, ...]` in the order they were asked, open and closed (a closed one stays 24 hours); `session` is a row id from `sessions.list` or a session key |

`ask.open`:

- The session comes from the kernel, never from an argument: the peer's parents are walked (at most 16) to the Claude Code process whose `sessions/<pid>.json` names a session (`caller_session.rs`). The folder, the branch (`.git/HEAD`, worktrees included) and the process's start time come from the kernel too.
- `question` is at most 2,000 characters. `choices` is 2 to 6 texts of at most 120 characters, none empty. `wait: true` is a blocking ask (`mode` `wait`), else `background`; `deadlineMs` (ms since 1970) belongs to a blocking ask and is when the row expires. `key` is 1 to 64 characters, made by the `ask` command for itself; with the caller's pid it makes a retried open return the same question: `{id, state}` with the row's current state, nothing saved, nothing emitted.
- 20 open questions per session and 100 in all.
- The reply comes at once. The finder then looks for which agent asked, off the op thread (below), and the Inbox item is raised when it settles.

`ask.wait` is served only to the asking process: the caller's pid and start time must equal the row's. `waitMs` is 0 to 50,000 (default and cap 50,000). It replies at once when the row is `answered`, `delivered`, `dismissed`, `expired` or `gone`, else when an answer or an end comes, else `{"state": "open"}` at the end of `waitMs`. A reply that carries an answer moves an `answered` row to `delivered`. The same process asking again gets the same answer (a `delivered` row still hands it over), so a reply lost on the way loses nothing. A closed socket ends the wait; the 1 s tick then decides whether the asker is gone.

`ask.mine` needs a session as `ask.open` does. It lists the rows that are `open`, have `mainMayAnswer`, whose asker is `subagent`, `codex` or `antigravity` (never `main` or `unknown`), and whose session is the caller's. Without `waitMs` it answers at once; with it (at most 50,000) it waits until the list is not empty or the time ends. It waits on one slot every publish wakes.

`ask.answer`, the person (app tier: Chat, the notch; the Inbox's answer comes through `inbox.answer`): any `open` question. `choice` is the 1-based number of a choice; `text` is up to 10 KB. An agent (agent tier) is taken only when all of these hold: the question is `open` with `mainMayAnswer`, its asker is `subagent`, `codex` or `antigravity`, the caller's kernel session is the question's session, and the caller is the main session: the finder must find the caller's own `notchling answer` command (command match, up to 5 s) in the session's own transcript and in no subagent's. The answer is recorded `by: main`. A caller that fails any of these gets `forbidden` `Only the person answers this question.`; that includes an agent in no session, another session, a sibling subagent, and any question from `main` or `unknown`. A question that is no longer `open` is not an error: it replies `{"answered": false, "state", "by"?}`.

First answer wins: the daemon marks the question in memory under one lock, then one conditional write (`WHERE state = 'open'`) saves it. A second answer or a dismiss that finds the mark replies with the state and the winner's `by` (`mac`, `phone`, `main`) and writes nothing. A mark whose write fails is dropped, so a daemon that stops between the mark and the write finds the question `open` again.

`ask.dismiss` refuses an agent with `forbidden` `Only the person answers this question.` and otherwise takes the same mark. The next `ask.wait` replies `{"state": "dismissed"}`.

Refusals, exact words. `bad_request` unless noted:

- `ask.open`: `Ask a question first.`; `That question is over 2,000 characters.`; `Give 2 to 6 choices.`; `A choice is empty or over 120 characters.`; `On a Worker, give choices (--choice): the answer comes from your Mac's Inbox.` (only on a node that is a Worker in its cluster); `key is needed`; `forbidden` `Notchling can't tell which session is asking.` (no Claude Code session in the parents, or no pid); `failed` `20 questions from this session are already waiting.`; `failed` `100 questions are already waiting.`; `failed` `Couldn't save the question.`. A refusal after the session is known saves nothing and records one `session.ask` event with `then: refused` and counts only; a refusal before it records the session as `unknown`.
- `ask.wait`: `id is needed`; `No such question.`; `forbidden` `Only the command that asked can wait for this answer.`.
- `ask.mine`: `forbidden` `Notchling can't tell which session is asking.`; `failed` `Couldn't read the questions.`.
- `ask.answer`: `id is needed`; `No such question.`; `Answer with a choice or text.` (neither, both, empty text, or a `choice` of 0); `That answer is over 10 KB.`; `No such choice.` (a number past the choices, or choices none); `forbidden` `Only the person answers this question.`; `failed` `Couldn't save the answer.`.
- `ask.dismiss`: `id is needed`; `No such question.`; `forbidden` `Only the person answers this question.`; `failed` `Couldn't save the answer.`.
- `ask.list`: `failed` `Couldn't save the answer.` when the store can't be read (the words are shared with the writes).
- Every gated op: `forbidden` [`ACTING_OFF`].

A row on the wire: `{id, session, sessionId?, asker, agentId?, label?, agentType?, model?, folder?, branch?, question, choices?, mainMayAnswer, mode, state, waiting, answer?, choice?, by?, createdMs, updatedMs, closedMs?}`. `asker` is `main`, `subagent`, `codex`, `antigravity` or `unknown`; `mode` is `background` or `wait`; `state` is `open`, `answered` (taken, not yet handed to the asker), `delivered` (the asker got it), `dismissed`, `expired` or `gone`. `session` is the session key (`Agent::outbox_key()`: the job's short id, else the row id; until a scan lists the session it is the Claude Code `sessionId`, and the next scan re-keys the rows). `waiting` says a waiter is connected. `answer` is on `ask.list` and the topic only (app tier), never on `ask.mine`. `label`, `agentType` and `model` are the agent's, from its transcript, and say who asked; they prove nothing.

Who asked (the finder, off the op thread, again on each file event in the session's transcript folder, for 10 s from the open; without a watcher every 500 ms): a delegated Codex or Antigravity job is a process on the walk whose executable is this `notchling` and whose command line is `notchling delegate codex` or `agy`; the row is `codex` or `antigravity`, labelled `Codex job · delegated by «name»` (the delegator found the same way) or just `Codex job`. Otherwise, over the session's transcript and its subagents' (written in the last 10 minutes, at most 64 files, each read from its last 256 KB): if the asking process's stdout is a regular file named `….output` and a transcript holds a Bash tool result whose background-launch path is that file (compared canonical), that transcript's agent asked; else the Bash `tool_use` whose command, split into simple commands at `&&`, `||`, `;`, `|` and newlines and into shell words, holds one whose words after the program equal the process's command line after its program (the program matched by the file name `notchling`; a `$`, a backtick or `<<` outside single quotes never matches; `tool_use` ids another open question holds are skipped; at most 10 minutes older than the open). One transcript matches: the main one makes the asker `main`, a subagent's makes it `subagent`. None, or more than one: `unknown` (after the 10 s). A found asker is saved and published as `ask.changed`; the `tool_use_id` is kept on the row, and for a delegated job it is empty.

Topic `asks` (app tier, so an agent never reads a question or an answer): `ask.changed {row}` after every insert or change (the row as above, with `answer`), and `ask.removed {id, session}` when the hourly sweep deletes a closed row (24 hours after `closedMs`, with its answer). A client reads `ask.list` once and follows the topic.

Timing. A 1 s tick checks every `open` or `answered` row: a blocking ask (`mode` `wait`) past its `deadlineMs` is `expired`; a row with no waiter connected whose asking process has ended (no such pid, or a start time that differs; with no start time saved, no pid and no parent either) is `gone`. A connected waiter is never checked. Restart: `AskOps::load` runs between bind and serving, after the Inbox's load; it records `restored` for every `open` or `answered` row and raises each open one in the Inbox again under a fresh id (the old copy is dropped), so the `ask` command's reconnect with the same id finds its question and an answer given meanwhile is handed over at its next `ask.wait`.

The Inbox. One item per open question, raised once the finder settles: kind `question`, id `ask:<question id>:<ms>`, title `<label> asks · <branch>` (the label is the agent's name, `This session` for the main session, `This session or one of its subagents` for `unknown`; cut to 80 characters), detail the question cut to 400 characters, no expiry. Actions in order: one per choice (`choice_1` to `choice_6`, the label cut to 60 characters, none primary), Answer in Chat (`open`, primary when there are no choices, holds `{ask, session}`), Dismiss (`cancel`). The item's responder only takes the mark and queues the write for the loop, so the Inbox never shows an answer that was not taken; it refuses while `acting` is off and `open` is refused from a phone, as for every item. An answer resolves the item Answered with the choice's action (none for typed text) and `answered_by`; a dismiss resolves it Answered with Dismiss; `expired` and `gone` withdraw it. The answer text is never in the item.

Events, audit and Activity carry `session.ask`: `session`, `then` (`asked`, `found`, `answered`, `delivered`, `dismissed`, `expired`, `gone`, `refused`, `restored`), `asker`, `by` (`mac`, `phone`, `main`, `none`), `mode`, and the counts `chars`, `choices`, `answer_chars` and `waited` (ms), never the question or the answer. `ask.wait`, `ask.mine` and `ask.list` are not quiet ops.

Command line (`ask_cli.rs`, `ask_cli_args.rs`, `ask_cli_run.rs`):

```
notchling ask [--choice <text>]... [--main-may-answer] [--wait] [--timeout <seconds>] [--json] [--socket <path>] -- <question>
notchling asks [--wait] [--json] [--socket <path>]
notchling answer <id> (--choice <n> | -- <text>) [--socket <path>]
```

- `ask` makes a random `key`, retries `ask.open` for 60 s while the daemon is down, prints `Asked (<id>). Waiting for the answer.` on stderr, then calls `ask.wait` with `waitMs` 50,000 in a loop (a call times out at 60 s). If the daemon goes away it reconnects after 1, 2, 5 and 10 s, then every 10 s, and asks again with the same id. `--wait` sends `wait: true` and a `deadlineMs`: `--timeout` seconds (default 900) from now, and never later than `NOTCHLING_DELEGATE_DEADLINE_MS` minus 60 s when that variable is set (the Codex and Antigravity delegates set it); without `--wait` it waits without end. Answered: stdout `Answer: <text>` and `From: you (Mac)`, `From: you (phone)` or `From: the main session`, exit 0. `--json` prints `{"id","state","answer","choice","by"}` on stdout instead, for every closed state. Dismissed: stderr `No answer: the question was dismissed.`, exit 2. Expired or the deadline: `No answer in time.`, exit 124. `gone`: `The question is no longer waiting.`, exit 1. A refusal or no daemon (stderr: `Notchling isn't running. Ask the user to open it, then try again.`): exit 3. A usage error or anything else: exit 1.
- `asks` calls `ask.mine`; `--wait` loops on `waitMs` 50,000 until a question is listed. It prints each as `<id>  «label» (<asker>) · <branch> · <waited>` (`12s`, `3m`, `1h 5m`), the question, and `  <n>. <choice>` lines; `No questions waiting.` when none; `--json` prints the rows. Exit 3 with no daemon or on a refusal.
- `answer` prints `Answered.` (exit 0), `Already answered · Mac.`, `· Phone.` or `· Main session.` (exit 2), or `Already <state>.` when the question closed some other way (exit 2); a refusal or no daemon is exit 3.

## `awake_ops.rs`

What the menu bar cup shows: whether the daemon holds the Mac's power assertion now. App tier, read only,
no switch, `OpSpec::APP_QUIET` (a success is not written to `audit.jsonl`; the app asks once on each connect).
Additive: an older daemon answers it as an unknown op, and the app then shows the cup empty.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `awake.state` | app | `{}` | `{holding: "system" \| "display" \| null}` |

The daemon holds the assertion only while an app is attached (`awake_loop.rs`), so the reply is `null` with no
app, and for the first tick (2 s at most) after one attaches. Each change of the hold is an event on topic
`settings` (which agent-tier clients may follow too, like the other settings events): `awake.changed {holding}`
(taken, swapped between `system` and `display`, let go), sent only when the hold changes and never for a refused one. `engine::awake::state_json` and `holding_in` are the one
form of the reply and the event.

`wake_loop.rs` (continue agents after sleep, setting `continueAfterSleep`) has no op: it types into a cut-off
job through the same path as `session.reply` and so only while `acting` is on and an app is attached.

## `bridge_ops.rs`

Milestone 4's phone bridge in the daemon: the app-tier `bridge.*` ops over the engine's
[`Bridge`] (E5, TLS on the LAN port, the tunnel origin on loopback, the router).

The bridge is off at every start, whatever a file says: it binds no port and writes nothing
under the data folder (`AgentConsole`) until the app's `bridge.set {"on": true}` in this run
(decision 0007's note: files at rest are not a tier boundary). While the Swift app still runs
its own bridge it holds both ports, so turning this one on then fails with a busy port and says
so (decision 0011: one owner).

## `capabilities_ops.rs`

`daemon.capabilities`: agent tier, read only, not switched, `Quiet` in `op_kinds.rs` (an agent calls it freely and it is not an acting call). `notchling capabilities [--json]` prints it. Args `{}`.

Reply: `{api, daemon, caller: {tier, tool, verified, session?}, app: {attached, followsInbox}, switches: {acting, bridge, accounts, vault, install, cluster}, ops: [{op, now, switch?, phase?}]}`.

- `caller.tool` is `claude` for a verified session, `shell` for any other agent-tier caller and `app` for the app. `session` is only there when verified. `folder` and `organization` come with the identity work of the call record (step 1) and are left out until then; the reply never holds a secret, an email, an account name or Inbox text.
- `ops` lists every op of `commands.rs` (the registry) once. `now` is `open`, `needs_consent`, `needs_switch` (with `switch`), `app_only`, `not_yet` (with `phase`), `never` or `internal`, for this caller at this moment; the app sees every op `open`. The consent counters (`consent`) are left out until the consent request exists (step 2).

### `data.reason`

An error's `data` carries `reason`, one of a closed list the command line turns into an exit code (`contract.rs`, `REASONS`): `usage`, `bad_value`, `secret`, `unknown_topic`, `unknown_key`, `key_reused`, `not_running`, `untrusted_daemon`, `old_daemon`, `timeout`, `switch_off`, `app_only`, `no_app`, `not_yet`, `never`, `login_user`, `internal_op`, `other_session`, `other_organization`, `unknown_owner`, `no_session`, `needs_consent`, `busy`, `denied`, `cancelled`, `expired`, `withdrawn`, `already_answered`, `some_left`, `stale`, `signed_out`, `credits_out`, `limit_reached`, `pool_full`, `unknown_tool`, `unknown_pool`, `ambiguous_pool`, `failed`, `internal`, `other`. The daemon sends the ones it knows (`switch_off` with `switch`, `no_app`, `never` with `never: true`, `unknown_key`, `unknown_topic` for a topic `events.subscribe` does not know (answered before any check of who is asking, and never recorded as a refusal), `bad_value`, `busy`, `already_answered`); the command adds `usage`, `not_running`, `untrusted_daemon`, `old_daemon` and `timeout`. `usage`, `bad_value`, `secret`, `unknown_topic`, `unknown_key`, `key_reused`, `unknown_tool`, `unknown_pool` and `ambiguous_pool` are caller mistakes and exit 2 (`bad_request`); `limits --tool` says which tool or pool was wrong and lists the choices. An error with no `reason` is read by its `code`: `bad_request` is `bad_value`, `forbidden` is `other`, `needs_approval` is `no_app`, `failed` is `failed`. The field is additive.

A refusal by tier of an app-tier op from an agent is `forbidden` with the registry's answer (`Handler::agent_path`): `app_only` for the app's own views, `not_yet` with `phase` and `ask` for an op whose agent path comes in a later phase, `never` with `never: true` for a user-only op, `internal_op` for the hook and node ops. `crates/notchlingd/tests/golden/agent-paths.json` and `docs/agent-paths.md` list every op's place; `GUARD-AGENT-PATH` checks them.

## `catalog_ops.rs`

The model catalog in the daemon (decision 0016, phase 1): one [`CatalogService`] owns the
engine's `Catalog` (the data file with the user's `catalog.json` laid over it) and the live
lists, and serves `catalog.get`. Agent tier, read only, not switched: it reads Codex's cache
file and the daemon's own cache, and the one thing it writes is that cache.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `catalog.get` | agent | `{tool: "claude" \| "codex" \| "antigravity"}` | see below |
| `catalog.roles` | app (quiet) | `{}` | `{roles, override}`, see below |

| Event | Topic | Body | When |
| --- | --- | --- | --- |
| `catalog.changed` | `tools` | `{tool}` | a fetch of Claude's list lands, or a loaded `agy acp` session reports options that differ from the cached ones |

```json
{"tool": "claude", "fetchedAt": 1794150245.0,
 "models": [{"id": "claude-opus-5-5", "name": "Opus 5.5", "tier": "current",
             "contextWindow": 400000, "efforts": ["low", "medium", "high", "xhigh", "max"],
             "defaultEffort": null, "price": {"input": 4.0, "output": 20.0, "cacheRead": 0.2},
             "borrowed": false}]}
```

- A `borrowed` model also has `borrowedFrom`, the known model whose price and window it uses.
- An unknown or missing `tool` is `bad_request`.
- Where each list comes from (the spec's table): Claude's is Anthropic's `GET /v1/models`, read
  with the main login's token and cached for a day; while none has ever been read (no token,
  or every fetch failed), Claude Code's own `additionalModelOptionsCache` in its main
  `~/.claude.json` (read only, re-read when its mtime changes); else the data file's. Codex's
  is the `models_cache.json` Codex keeps (re-read when its mtime changes); Antigravity's is the
  Model and Thinking Level options the last loaded `agy acp` session reported, cached.
  `fetchedAt` is when that list was fetched or seen (the file's mtime for Codex's and Claude
  Code's), `null` for the data file's list.
- A call for Claude when its list is due (a day old, or none) starts a fetch on a thread (one at
  a time) and answers from what it has; the fetch ends as `catalog.changed {tool}` on `tools`.
  It runs only while `accounts` is on, with the main login's access token read from Keychain by
  [`ClaudeAccounts::live_token`], which only reads the live login, never renews anything and
  answers nothing for an expired one. A failed fetch keeps the old list, and a try that found
  no token or failed is not repeated for [`RETRY_SECS`]. After the endpoint refused a login
  (400, 403 or 404; a 401 or 429 passes with time) the same token is not sent again for
  [`REFUSED_RETRY_SECS`] (a day), told by its SHA-256 fingerprint, never kept itself; a new
  live token is sent at the next try. The first failure of a run is logged
  to standard error by its status alone, never its body or the token. Chat asks at start, every hour and when
  a Claude picker menu opens, so the list is fetched about once a day while Chat runs.
- The user's `catalog.json` (beside the socket) fixes prices, windows and names, entry by
  entry; it never adds a model to what a session may start on. It is read once, when the
  daemon starts, so an edit applies at the next start (and the cost cache then reprices the
  models whose price changed). Its shape is the data file's, per tool (`claude`, `codex`,
  `antigravity`): `prices` (a list of `{"match": "fable-5-3", "input": 9.0, "output": 45.0,
  "cache_read": 0.3}` in dollars per million tokens; a Claude key may be bare or the full
  `claude-` id, another tool's is its whole id), `windows` and `names` (objects keyed by the
  full model id). An entry that doesn't parse, or a negative price, is skipped alone.
- Codex and Antigravity models also carry roles for `notchling delegate-models --for <role>`: `picks` (`{"model": "gemini-4-hydrogen", "effort": "high", "roles": ["review"], "use": "one line"}`) and `not_for` (`{"match": "flash", "roles": ["review"]}` or `{"effort": "ultra", "roles": ["review"]}`). In the override file a pick replaces the compiled-in ones for the same model id (empty `roles` removes them) and may name a model only the live list reports; a `not_for` entry replaces the one with the same `match` and `effort` (empty `roles` removes it). A role never lets a session start on a model the allowlist refuses; it only names one. The command line (`delegate-models`, no daemon) reads the same file; `--for` reads the data file, then the override, then the live list: a marked model that is gone gives way to the provider's own replacement (Codex's `upgrade`) or the newest live model of its family (the codename word, the number compared numerically: `gemini-4-hydrogen` to `gemini-4.1-hydrogen`), said in a `note:` line; a newer family model while the marked one is live is a note only. A `not_for` entry may name a `match`, an `effort` or both; a model or effort it excludes is never printed by `--for`, not even as a provider hint or family successor. A `not_for` entry for `review` covers `review-final`, `review-secrets` and every other `review-…` role too. For a role with two picks (`review-secrets`) the second is never the first model, never one the catalog marks not for review and never one whose pool is used up; when no model qualifies `--for` prints the one pick and a `note:` saying there is no second model. Each pick marked for a role is one seat and a role never prints more picks than it has seats: when a seat's own model is out, its stand-in is first a model the user's override file marks for that role, then the ladder; a seat whose model another seat already stands in with adds nothing; the no-second-model note comes once, after all seats, only for a role with two or more seats that ends with one pick because another had no room. `--for` takes `--for <role>` or `--for=<role>` and nothing else (an empty role or an extra argument exits 2); with `--json` it prints `{"role", "picks": [{"tool", "model", "effort"}], "notes", "error"?}`. A pick with empty `roles` in the override needs no `effort`. With the daemon running and accounts on, `--for` also reads each tool's pool (`delegate.quota_status` with `pool: true`) and picks the account too: it drops accounts that are signed out, not turned on for delegated work (Claude: `delegateClaudeAccounts`; Codex and Antigravity: `delegateCodexAccounts` and `delegateAgyAccounts`, where an empty or unset list means every account and the pool rows carry `off: true` for an account not on the list, with the note `turned off for delegated work`), past 85% of the 5-hour or weekly limit, or holding a stored limit hit for the model's pool, then skips an account at its job cap (at most 2 live Gemini jobs on an Antigravity account; at most 1 live job on an account past 70% used) with a note saying why, and takes the best of the rest: the most room first (the larger of 5-hour and weekly used, plus 10 points per live job, in bands of 10; unknown last), then the sooner reset, then the active login, then the listed order. `delegate claude --account auto` ranks accounts with the same function (`pool::rank`), skipping the asking session's account unless it is the only one left. An account list with every account at its cap is refused with `limit_reached` (`every account with room is at its job limit`). Cost per job is the same on every account of a tool, so it ranks models (the role ladder), not accounts. An active Codex or Antigravity login the stored hits already show as out gives way to another login the switch mode can reach. A tool with no account left is skipped like an out pool. Each pick then carries `account` (for Claude the id `--account` takes), `accountLabel`, `active` (false means the job needs a switch of login first) and `reason` (`ann@work.com: 5h 12%, week 40%, 1 running`); text mode prints the reason as a `note:` line. With no daemon or no pool the picks are unchanged.
- Codex and Antigravity models also carry roles for `notchling delegate-models --for <role>`: `picks` (`{"model": "gemini-4-hydrogen", "effort": "high", "roles": ["review"], "use": "one line"}`) and `not_for` (`{"match": "flash", "roles": ["review"]}` or `{"effort": "ultra", "roles": ["review"]}`). In the override file a pick replaces the compiled-in ones for the same model id (empty `roles` removes them) and may name a model only the live list reports; a `not_for` entry replaces the one with the same `match` and `effort` (empty `roles` removes it). A role never lets a session start on a model the allowlist refuses; it only names one. The command line (`delegate-models`, no daemon) reads the same file; `--for` reads the data file, then the override, then the live list: a marked model that is gone gives way to the provider's own replacement (Codex's `upgrade`) or the newest live model of its family (the codename word, the number compared numerically: `gemini-4-hydrogen` to `gemini-4.1-hydrogen`), said in a `note:` line; a newer family model while the marked one is live is a note only.
- `catalog.roles` is what Settings > Skills & Models shows under Models by Job: the choice `notchling
  delegate-models --for <role>` makes for each role, with where it came from. It reads the user's
  `catalog.json` afresh on every call (so an edit shows at once, unlike prices and windows, which
  are read at daemon start), the data file, Codex's `models_cache.json` (with its `upgrade` hints) and
  Antigravity's cached list. Read only, app tier, quiet.

  ```json
  {"roles": [{"role": "review", "choices": [
      {"tool": "antigravity", "marked": "gemini-4-hydrogen", "model": "gemini-4.1-hydrogen",
       "effort": "high", "source": "live", "note": "gemini-4-hydrogen is gone; using gemini-4.1-hydrogen (same family, newer)",
       "advice": "Review after each task. ...", "checked": true}]}],
   "override": {"path": "/…/Notchling/catalog.json", "state": "missing" | "found" | "unreadable"}}
  ```

  `roles` lists `review`, `review-final`, `review-secrets` and `spec-check` first, then any other
  role the catalog marks; a role with no pick has `choices: []`. `source` is `override` when the pick
  is the user's own entry, `live` when the marked model is gone and its successor stands in, else
  `built_in`. `model` is `null` when nothing live is in the marked model's family. `checked` is
  false while the tool's live list is unknown (Antigravity's, until a session reported it): `model`
  is then the marked one, not verified, or `null` with a `note` when the catalog says that model (or effort) is not for the role. `note` is English text from the engine, the same as the
  command line's `note:` line. `override.state` is `unreadable` for a file the loaders skip (not
  JSON, or not an object).
- The same catalog is read elsewhere in the daemon: `cost.summary`'s prices (`cost_ops`), the
  `session.new --model` check (`control_ops`, through [`CatalogService::is_allowed`]: the
  built-in models plus the live lists, a Claude id in the shape `[a-z][a-z0-9.-]*` with an
  optional `[1m]`), and the phone's `models` list and `modelId` (`bridge_backend`). A `/model`
  sent through `session.command` isn't checked against it yet.

## `models_ops.rs`

`notchling models` and Settings > Skills & Models > Refresh Models: read each tool's own model list, report what changed, and (for `models.update`) write Notchling's copy.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `models.check` | agent | `{skills?, force?}` | the report, nothing of Notchling's written |
| `models.update` | agent | `{skills?, force?}` | the report, after writing |

- Sources, read only, no login and no token refresh: Claude Code's list from Anthropic's `GET /v1/models` with the live login's access token (only while `accounts` is on; asked at most once a minute and through the same refused-login gate as the background fetch, so an agent can't loop api.anthropic.com; an empty answer is an error, "Anthropic listed no models"; otherwise the report says it was not read and the lists Notchling has stay); Codex's from `codex debug models` (Codex's own catalog; it may refresh Codex's own `models_cache.json` and may renew Codex's login, so it is not run while a Codex session is live, whose rollout changed in the last 30 minutes or has an open turn, and the report says so); Antigravity's from `agy models`, whose id-shaped lines (`[a-z0-9][a-z0-9._-]*`) are `<model>-<level>`, so a model's efforts are the levels listed for it (`xhigh` only where listed); a model listed at a single level is keyed by that whole id. The tools are found again on each call. Output is read through a process group with a deadline and a 4 MB cap. A tool that can't be run, lists nothing, or lists less than half of the models Notchling had (3 or more) keeps its old list and the report says why; `force` accepts the shrink.
- `update` writes: Claude's and Antigravity's lists into `live-models.json` (`catalog.changed {tool}` when they differ; a loaded `agy acp` session keeps the per-model efforts the listing gave), and Codex's, when it differs, as a trimmed `codex-models.json` beside it (same shape as `models_cache.json`; whichever of the two files is newer is Codex's list for `catalog.get`, `delegate-models` and the delegate checks). It never writes `~/.codex`, `~/.gemini` or `~/.claude`, the override file or a price, and never changes a role pick.
- `skills` (default true): after `update` from an app-tier caller, the `notchling-delegate` and `notchling-models` skills are rewritten through `install.apply {what}` (so only while the `install` switch is on and only skills Notchling wrote); an agent-tier caller gets "skills not rewritten (needs the app)"; `check` and an off switch only say what would change. A bad `skills` or `force` is `bad_request`.
- Reply: `{applied, changed, tools: [{tool, source, read, note, total, first, added, removed, efforts: [{model, added, removed}], unpriced, written}], suggestions: [text], skills: [text], priceHelp, text}`. `suggestions` are role picks to review (a marked model that is gone or has a newer one in its family, or no longer offers the marked effort) and are never applied; `unpriced` are models with no price in the data file or the override; `text` is the report as the command line prints it.
- `notchling models [check] [--json]` and `notchling models update [--json] [--no-skills]` call these; `--force` passes `force`; exit 0 report made, 1 refused or failed, 2 not running or a wrong command. A list read for the first time (`first`) has no diff to show; it says so. The app waits up to 120 s.

## `cost_profile_ops.rs`

The Cost Profile's Set Up ([decision XXXX](decisions/XXXX-cost-profile.md)): one table of models and efforts, planned, applied, undone and checked per tool. Never `cost.report`; that name and `crates/engine/src/cost/` belong to the spend report.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.profile.get` | agent | none | `{profile}` |
| `cost.profile.set` | app | `{preset?, picks?, habits?, tools?, guards?, guard?: "log", "off" or "block", reset?, expect?}` | `{profile}` after saving; `profile.guard` is `{level, set_up, on}` |
| `cost.setup.plan` | agent | `{consent?, wait?}` | `{on, plan}`; writes nothing |
| `cost.setup.apply` | app | `{consent?, wait?, parts?}` | `{on, applied, failed, results, plan}`; with `install` off, the plan and `message` |
| `cost.setup.undo` | app | `{tool, parts?}` | `{on, tool, results, conflicts}` |
| `cost.setup.check` | agent | `{resolve?: {id, choice: keep or restore}}` | `{on, rows, drift}`; `resolve` is app tier and needs `install` on |

- `profile`: `{preset, custom, tools, picks, habits, table, presets, floors}`; an app-tier caller also gets `guards`, `imports` (one `{source, kept, report}` per rule file read, the lines taken from it, each with where it went) and `imported` (the first of them, or `null`). Each hand-written rule file has its own action id, `claude.rules.replaced.<file>`, and a pointer file its path under `~/.claude`, `claude.pointer.<path>` (`claude.pointer.agents/CLAUDE.md`). `table` is `{role: {tool: {model, effort, own, notes} or null}}` for the seven roles and `claude`, `codex`, `agy`; `notes` say a floor raised a pick, a family moved, an effort clamped or a list was unchecked. `presets` is the same table for each preset.
- `set`: `picks` is `{"role.tool": "model effort" or null}`, `habits` `{name: number or null}` (each name has a range; outside it is refused), `tools` `{claude, codex, agy: bool}`, `guards` `{name: level or null}`, `reset` clears picks and habit edits. Everything else is refused, and the preset must be one of `saver`, `balanced`, `quality`.
- `consent` names parts of files the person owns that Set Up may change: `rules` (replace a hand-written model rule), `pstack`, `orchestrator`, `orchestrator_new`, `codex_agents`, `codex_config`. A part without its consent shows as `offer` with its diff and is not written. `wait` turns on the rule's `notchling wait` lines (off until that command ships).
- A plan action is `{id, tool, path, part: file or keys or block, kind: create, update, remove, unchanged, skip or offer, state, needs, reason, diff, keys, notes}`. To an agent, the `diff` of a `keys` action (`settings.json`, Codex's `config.toml`) is empty: it gets the changed keys and their before and after only.
- `apply` writes the record of a change to `daemon/cost-setup.json` before it makes the change (and a record it cannot save stops everything unchanged), makes a backup of every file it changes (`<file>.notchling-setup-<stamp>`, never replacing an existing file; a backup the record names is never pruned) and refuses a path with a link in it; the old rule files are removed only when their replacement was written; a damaged record is an error, not an empty one; a failure part way stops, keeps what was done and answers `failed` with the results as error data. `undo` per tool puts back each file, key and block from the manifest and reports a `conflict` for anything changed since, leaving it.
- `check` rows: `{id, tool, path, state: in_step, outdated, edited, missing, changed_by_tool, returned or skipped, detail}`.
- `notchling cost setup [--apply] [--consent a,b] [--wait] [--json]`, `notchling cost check [--json]` and `notchling cost undo <claude|codex|agy> [--json]` call these. Setup is a dry run without `--apply`. The command line is agent tier, so `--apply` and `undo` are refused with "Only the Notchling app writes these files"; exit 0 done, 1 refused or failed, 2 not running or a wrong command.

## `cluster_ops.rs`

Cluster plan B ([plan](superpowers/plans/2026-11-13-cluster-v1-b-nodes.md)): this machine as a node of one
cluster over pinned TLS 1.3 on port 47823 (Tailscale addresses only). The `cluster` switch is off at every
start: no cluster port is bound and nothing is dialed until `settings.set_switch {"switch": "cluster", "on": true}`
from the app in this run, or `cluster.join` (below), or a restart of a headless member (below).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cluster.status` | agent | `{}` | `{cluster: {id, name, term, home, vault} \| null, joining: {since, cluster, primary, answered} \| null, me, members: [Member], jobs: [Job], main: [session id], kept: [session id], claims: [Claim], sideCopies: [SideCopy], waiting: [{session, node, name, title}], link, listening, tailscale, error}`; `jobs` is the 50 newest dispatched jobs, `[]` with no cluster, each `{id, node, tool, cwd, state, session, qualified, detail, createdMs}` |
| `cluster.create` | app | `{name}` | `{cluster: <id>}`; this node is its home (primary) and reference, and `cluster.status` has the rest |
| `cluster.join.token` | app | `{}` | `{token: "nlj1.…"}`, one use, 10 minutes, at most 16 open at once (the oldest is dropped); a non-home member asks its home, which records that member as the maker. Only the app may ask (maintainer 2026-11-16): a terminal or agent is refused, so there is no `notchling cluster token`, and the home answers a forwarded call only from a client member at app origin |
| `cluster.invite` | app | `{node, name, canBeMaster?, acting?}` | `{token: "nlj1.…", expiresMs}`: a join token bound to one machine. `node` is the machine's 16 character id, `name` is checked like a machine name (`forms::name_problem`), `canBeMaster` and `acting` default to false. One use, 10 minutes, and it shares the join token caps (4 open per maker, 16 in all; the oldest is dropped). A node whose id differs from `node` that presents it is refused ("this token was made for another machine"). The machine that presents it joins with no Add click: the primary approves it, sets `canBeMaster` and `desired.acting` from the invite, and raises the inbox notice `invite-joined:<node>:<ms>` ("<name> joined the cluster", detail "Added over SSH from <maker> · <os> <arch> · <node>"); a node already Pending from an ordinary token stays Pending and still needs Add. Only the app may ask: a terminal or agent is refused (`forbidden`, "only the Notchling app makes invites"), so there is no CLI for it. A non-primary Mac forwards the call to the primary with app origin; the primary answers a forwarded call only from a client member at app origin, which names who asked as `minter` (the maker the invite is counted against), and refuses a non-member `minter` ("only a member makes invites") and any call that reaches it as a non-primary ("only the primary makes invites"). Other refusals: `bad_request` for a node that isn't 16 hex characters, a bad name or a non-boolean flag, `failed` ("this node is in no cluster") outside a cluster. The token carries the primary's addresses, port and certificate fingerprint like `cluster.join.token`, and the secret is in the reply only |
| `cluster.join` | agent | `{token}` | `{state: "pending" \| "joined"}` |
| `cluster.member.set` | app | `{node, canBeMaster?, client?, reference?, acceptsDelegation?, headless?, desired?, consentId?}` | `{}`; `cluster.status` shows the member as stored |
| `cluster.remove` | app | `{node}` | `{}`; the member shows `state: "removed"` in `cluster.status` |
| `cluster.failover.set` | app | `{value: "off" \| "30m" \| "1h"}` | `{value}`; journaled on the primary, a client member's call is forwarded there |
| `cluster.main.set` | app | `{id, main}` | `{}`; `main: false` is "Keep on <machine>", `true` undoes it; the primary applies it (a client forwards it), the id is at most 256 bytes with no control characters |
| `cluster.move_home` | app | `{to}` | `{started: true, moving: [session id], staying: [[session id, reason]]}` once the check passes; the primary runs the handover (a client forwards it) and refuses with the reason when `to` isn't a ready, online Can Be Master member that passes the promote check, or while the resume proof isn't recorded (`"Moving the primary needs the resume proof first"`). The other refusals: `"A move is already running"`, `"This machine is in no cluster"`, `"<name> is primary already"`, `"That machine isn't in this cluster"`, `"<name> can't be primary: Can Be Master is off"`, `"<name> is offline"`, `"<name> isn't ready: <first failing check>"`, the promote check's own text, and `"Couldn't start the move"`. The args must be exactly `{to}`. The rest runs in the background and ends in an inbox `notice` (`"<to> is primary now"` or `"Couldn't move the primary: <reason>"`) |
| `cluster.move.now` | app | `{}` | `{ok: true}`; ends the wait for turn ends: the working sessions that are moving are stopped mid-turn and named in `cluster.status` `move.cut`; refused (`"No move is running"`) when no handover runs |
| `cluster.promote` | app (the phone with acting and the bridge on; never an agent) | `{node, confirmed?}` | Makes the named Standby the primary when the old primary can't be reached; forwarded to `node` (an App-tier origin travels with it) and run there. `{relayed: true, text}` when the primary, or a peer, still reaches the old primary (nothing changes), `{needsConfirm: <risk text>}` when it can't be reached and `confirmed` is not true (nothing changes), `{step}` once the promote runs (it goes on in the background; `cluster.status` `promote` carries the rest), or an error. |
| `cluster.take_back` | app (the phone with acting and the bridge on; never an agent) | `{}` | Takes the primary back to this machine, which was the primary and was replaced. Each of this machine's side copies that lies outside `<data>/cluster/copies/<session>/<set>/` is moved there first (never overwritten, never deleted; the old path is journaled as the copy's new path), then this machine asks the primary to move home here (`cluster.move_home {to}` forwarded with an App-tier origin) and answers with that answer. Refused with `"This machine is already the primary"`, `"This machine is in no cluster"` or `"<path> already holds a copy, so <path> was not moved"`; any failure stops the take back and the files already moved stay moved |
| `cluster.continue_here` | app (the phone with acting and the bridge on; never an agent) | `{id}` | `{id, claimed: true}`: this machine claims a session that waits for another machine (a new claim, `n + 1`, journaled at the primary), its Waiting gate goes and its `session_waits` item closes. `"That session isn't waiting"` when `waiting` doesn't list it; a plain error (`"Couldn't claim <id> on this machine: <reason>"`) when the primary can't be reached, and the session keeps waiting. The app and the phone confirm before they call it |
| `cluster.side_copy.hide` | app | `{session, node}` | `{hidden: true}`; hides the side copy from lists (recorded at the primary with an App-tier origin). Nothing on disk changes |
| `cluster.follow` | app | `{id: "<node>/<session>"}` | `{following: true, id, until}` (`until` in ms; see Remote sessions) |
| `cluster.dispatch` | agent (the app for anything but a delegate; see Dispatch) | `{node, key, tool: "claude" \| "codex" \| "agy" \| "shell", cwd, model?, effort?, text?, command?, code?: "folder" \| "send", secrets?}` or `{node, key, delegate: [args]}` | `{job, state, session, qualified, warning}`; a delegate adds `{exit, out, err}`; a Claude job's `text` is the new session's first message, and `warning` says when it could not be queued |
| `shell.stop` | app | `{id: "shell:<job>"}`, or `"<node>/shell:<job>"` for a job on another node | `{stopped: bool}` |
| `cluster.return` | app | `{job}` | `{job, branch: "notchling/<node name slug>/<job>", node: <the node's name>}` |
| `cluster.allow.set` | app | `{node, names?, any?}` | `{}`; `names` replaces the vault secrets a job on that machine may carry, `any` allows every name; a field left out stays as it was; relayed to the home from a client |

- `cluster.status` carries the record of sessions that moved (`cluster.record` writes it at the primary; it rides in every `Members` push, so a Standby and a client list it too): `claims` is `[{session, node, n, term, base_set, base_len, touched}]`, one per moved session, the machine that owns it now and its counter; `sideCopies` is `[{session, node, base_set, extra_bytes, repo_changed, path, at_ms, hidden}]`, work a machine did after the set its successor resumed from, never deleted or merged (a hidden copy stays in the list with `hidden: true`; `cluster.side_copy.hide` is the only way to set it and nothing unhides it); `waiting` is `[{session, node, name, title}]`, this machine's sessions that wait for the machine `node` (named `name`). Nothing writes `waiting` in production yet: the return-with-the-primary-off detection of Task 7 isn't built. Claims and side copies are never pruned.
- `cluster.status` `failover.takesOverAt` is always `null`: automatic failover isn't in v1 (the maintainer decided on 2026-11-16), so there is no lease and no timed takeover. The app offers no choice for it and never sends `cluster.failover.set`; the op and the `clusterFailover` value remain and act on nothing.
- The phone's bridge ops `cluster.machines {}` and `cluster.promote {node, confirmed?}` (protocol `agentconsole.v1`, see `protocol/README.md`) aren't local API ops: the bridge answers them through the daemon (`bridge_machines.rs`). `cluster.machines` maps `cluster.status` to `{machines: [{id, name, online, canBeMaster, ready, setAt?, canResume}]}` (every active member, online or not; `setAt` only where the machine it reached knows it); `cluster.promote` needs the phone's `acting` switch, is audited (`cluster.promote` and `cluster.promote:refused:<reason>` rows), is never held or relayed, and returns the daemon's `cluster.promote` answer as `{step?, relayed?, text?, needsConfirm?}`.
- `cluster.status` carries `promote`, the running or last promote's state (`{node, step, text?, error?}`, `null` when none ran since the daemon started; steps include `relayed`, `confirm`, `failed` and the engine's promote steps) and `failover.takesOverAt` (`null` until the timed takeover exists; always `null` today). Items: on a Standby, `primary-unreachable:<term>:<since>` (60 s without the primary or a peer reaching it; `<since>` is the outage's start on the boot clock in ms, so a second outage in the same term raises a new item; `Move to <name> Now`, then `primary-unreachable:<term>:<since>:confirm` with `Move Anyway` when the risk text is needed), on a client that can't be master `no-primary:<term>:<since>` (2 min), `failover:<term>` after a promote, `paused-step:<term>:<session>:<k>` (Continue or Done) for a session whose step was cut by the primary's loss, and `paused-step-failed:<term>:<session>` when Continue couldn't be sent to the session. A watcher withdraws its own open items of an earlier outage, also after a daemon restart. Answering Move, Move Anyway or Continue needs acting on.
- `cluster.status` carries `move`, the last handover's state (kept in `move-saga.json`, so it stays after the move ends and after a restart, until the next move starts; `null` when there was none): `{to, step, moving, staying: [[id, reason]], cut, stopped, failed: [[id, why]], unfenced, reason}` (`unfenced` is `null`, or why the old primary couldn't pause the moved sessions after the switch: they may then run on both machines). `cluster.changed` events carry no `move`: read `cluster.status`, as the app does every second while a move runs. `step` is `prepare`, `catch_up`, `freeze`, `final_snapshot`, `stop_old`, `switch`, `resume`, `announce`, `done` or `undone` (then `reason` says why). From `freeze` until the move ends the primary refuses `session.reply`, `session.answer`, `session.permission` and `codex.send` for a moving session with `"That session is moving to <machine>"`. From `final_snapshot` until it ends the primary is fenced: `session.new`, `session.move`, `cluster.dispatch`, `cluster.main.set` and `cluster.return` answer `"The primary is moving to <machine>"`, and no snapshot but the final one is taken (a turn end, the timer or a newly ready Standby waits until the move ends). Inbox items raised on the old primary in that window stay there and are named in the announce notice's detail.
- Node-only ops of the handover (Node tier, sent by the primary, answered by the machine that hosts or takes the sessions; none is an app or agent op): `move.freeze {sessions, to}`, `move.stop {sessions}` (`claude stop` or `codex.stop`; a successful `claude stop` counts as stopped, the session list isn't read again, R110), `move.switch {id, name, term, vault, members, sessions, set}` (the new primary checks the cluster, the term and its own membership, that it holds the final set `set` complete and that Claude Code trusts each moving session's folder, all before anything changes; then restores into a staging folder and takes term `term`, swapping the database in right before the takeover persists; any refusal answers code `refused`, a handover already running there answers `"A handover is in progress here"`, and a repeat for a term it already holds answers Ok), `move.resume {sessions: [id]}` (only from the machine that handed over, only while the receiver still holds that term; starts Claude Code sessions with `claude --bg --resume` and their recorded flags, skips ones already running or already started by an earlier try, and a repeat that arrives while one still runs waits for it; sends no message), `move.undo {sessions}` (unfreezes and restarts the stopped sessions).

- `joining` (additive) is `null` unless this node's own `cluster.join` is in progress, then `{since, cluster,
  primary, answered}`: `since` is the wall-clock ms when the join began, `cluster` the id from the token,
  `primary` the node id of the home the token names, `answered` `false` until that home says the join waits for
  approval, then `true`. `cluster` is `null` meanwhile; `joining` is back to `null` when the home approves,
  denies or doesn't answer. The token itself is never in it. `cluster.changed` carries the same body, so it
  fires when a join starts and when the home answers.
- `Member` is `{id, name, role, canBeMaster, online, client, headless, reference, state, versions, load, desired,
  acceptsDelegation}`; `role` is `home`, `standby` or `worker`, `state` `pending`, `active` or `removed`,
  `load` `{cpu, memUsedMb, memTotalMb}` or `null`, `desired` `{acting, bridge, install}`.
- `Member.versions` may carry `host` `{encrypted: bool \| null, home, user, free_mb}`, the machine's own report of
  its disk (FileVault or LUKS, read-only, at most every 10 minutes by a background thread, free space rounded down to
  256 MB); a node that hasn't reported yet, or reports an empty `home` or `user`, has no usable `host` and is not ready.
- `Member.versions` may also carry `bridge` `{port, fingerprint?}`, the node's own phone bridge: its LAN port (the
  configured port while the bridge is off) and the SHA-256 fingerprint of the certificate it serves (left out while
  the bridge is off or failed). The bridge's `hello` builds `cluster.nodes` from it (see `protocol/README.md`); a node
  with no `bridge` is listed with no addresses and an empty fingerprint, and one with no `fingerprint` with an empty
  fingerprint; a phone dials neither.
- `cluster.status` adds `ready` `{ok, reason, checks: [{id, ok, text}]}` to every active Can Be Master member (`id` is
  `encrypted`, `home`, `space` or `tools`; `reason` is the first failing check's text, or `null`). `cluster.changed`
  events carry the status without `ready`: read `cluster.status` for it. The space check needs twice the newest set
  and 5 GB, and the set's size comes from the node that answers: on the primary the newest set it staged (before
  any, the largest total of transcript lengths a Standby acknowledged, else 0); on a Standby the size of its own
  current set from the primary (the sum of the set's part lengths, 0 before one). So a Standby's own status and the
  primary's can differ on `space` while the sets are changing; the primary's figure is the one that decides whether
  a set is sent.
- `cluster.status` adds `replication` (additive; `[]` on a machine that isn't the primary and before the daemon
  has a sender): one `{node, setAgeS, sizeMb, workedAgeS}` per active Can Be Master member other than the primary.
  `setAgeS` is the seconds, at the reply, since the set that machine last acknowledged was made, `sizeMb` the size
  of what was sent for it (its tails, rounded up to MB), both `null` before any set arrived; `workedAgeS` is the
  seconds since the primary last saw a main session working (`null` if never since the daemon started). The
  app marks a machine behind when `setAgeS` is 900 or more and `workedAgeS` is smaller (a main session worked
  after that set). `cluster.changed` events carry the status without it: read `cluster.status`.
- `cluster.join` refuses `"this node is already in a cluster"`. With the switch off it turns the switch on
  when the app asks, or an agent while no app is attached (a headless machine), recorded
  as a `switch.changed` event (switch `cluster`, cause `user` or `cluster_join`); an agent's join while an app is
  attached is refused with the off message. An agent's join while no app is attached is a headless join: the
  joiner says so in its `Join`, the home records the member `headless` and the inbox item's detail says
  "Headless".
- At daemon start, a node whose `cluster.db` says it is an active, headless, non-client member of a cluster
  whose home is another active member turns the `cluster` switch on by itself (no app is attached then) and
  dials its home, recorded as a `switch.changed` event (cause `cluster_rejoin`) and a `cluster.step` event
  (`rejoined`, with the home as `peer`), and published as `settings.switch {switch: "cluster", on: true}`.
  A node in no cluster, the home itself, a member joined from the app, a client, or one with an app already
  attached stays off. Its other switches still come only from the home's `Members`/`HelloOk`; `vault` and
  `accounts` never follow. The home's app clears the mark with `cluster.member.set {node, headless: false}`.
- A join on the home raises the inbox item `node-join:<node>:<ms>`, kind `node_join`, actions Add (`allow`)
  and Deny; only `mac` or `phone` may allow it. Unanswered for 10 minutes it expires and the joiner is denied.
  The detail names who made the token ("Token made by <name>"), and Can Be Master defaults on for a Mac only
  when the maker is the primary or a member that has Can Be Master on.
- `notchling cluster join --token-stdin` reads the token from stdin only; a token among the arguments is
  refused.
- `cluster.status` on the primary (only there) adds `invites`: `[{node, name, expiresMs}]`, the open invites, oldest first, with no token and no maker. It is absent on any other member. `cluster.changed` carries it too. The audit has `cluster.step` events `invited` (`peer` is the maker: the primary for its own app, else the forwarding client) and `invite_joined` (`peer` is the machine that joined); neither holds a token (S8).
- `cluster.status` members carry `addrs` (the member's Tailscale addresses, as strings) and `port` (its cluster port), additive. They are not secrets (every join token carries them), so every caller of `cluster.status`, agents included, and every `cluster.changed` event sees them. The app reads the primary's address and port from them for the Reaches the Primary check. `versions.build` (a member's `versions`) is the build id of that node's binary (7 to 40 hex characters, with `-dirty` when the tree was), or absent when the binary was built without `NOTCHLING_BUILD`; `notchling --version` prints it as `notchling <version> (<build>)`. The app offers Update N Machines when two builds are known and differ.
- `notchling cluster reach <addr> <port>` (a new machine's check that it reaches the primary) opens one TCP connection with a 3 s timeout and says nothing else: `addr` must be an IPv4 address in 100.64.0.0/10 (loopback too only for a cargo-target build with `NOTCHLING_CLUSTER_LOOPBACK`), `port` 1 to 65535. Exit 0 and `reached <addr>:<port>` on stdout when it connects; exit 1 and a line on stderr (`refused`, `no answer in 3 s` or `no connection: <why>`) when it doesn't; exit 2 for a usage error or an address that isn't a Tailscale one. It never talks to the daemon, and `--json` and `--socket` are refused with the usage text.
- Join tokens and invites come only from the app. `cluster.join.token` and `cluster.invite` are app tier, and the CLI has no command for either (`notchling cluster token` was removed); the Add Machine flow's join Fix sends the token to the new machine on the stdin of one ssh call, never in an argument, an environment variable, a log or the audit.
- Status carries `failover: {value, armed, target}`: the primary's journaled value, whether the target has granted a lease at the
  current term, and the target's node id (or `null`). The settings key `clusterFailover` (class Ask) mirrors `value`: the journal on
  the primary wins, so an allowed agent `settings.set` is journaled first and fails (key unchanged) when the primary can't be reached.
- The failover value is set by `cluster.failover.set` (above; the app doesn't send it in v1) or an allowed `settings.set` of `clusterFailover`. The primary
  refuses the call from a member that isn't marked client (`client_home`).
- Topic `cluster` (agent tier): `cluster.changed` with the status body after a change other than load, and
  `cluster.refused {from, op, reason}` (also a `cluster.step` event, `refused`).
- Calls from other nodes run through the same ops as `ClientKind::Node` with the socket's checks, recorded
  as a `cluster.step` event (`call`, the op and the origin node as `peer`). `node.switch.set {switch, on}` from the home sets `acting`,
  `bridge` or `install` on a node with no app attached, recorded as a `switch.changed` event (cause `cluster_node`).
- Prompts on other nodes. A client node that has an app attached (`Room::can_answer`) sends every online linked
  member `node.follow {topic: "prompts"}` (a daemon const, not a wire.rs op; policy `client_plain`) when the link
  comes up and then every 30 s; the owner leases it for 60 s (`FOLLOW_LEASE_MS`) and answers
  `{following: true, topic, leaseMs}`. It stops when the app detaches or the node stops being a client, so the
  leases lapse within 60 s; a Worker never sends it. While a node has an active lease, it also sends each
  hook-prompt `prompt.pending` and `prompt.resolved` of its own (topic `prompts`, the bodies below) to those
  nodes only (and only those that are still active client members when the cluster driver sends it), as peer events
  (`Msg::Event`); a `prompt.pending` is first trimmed with the rule `prompts.list` uses (a row over 128 KB gets
  its `input` cut to `{}` and its text to 4000 characters and `trimmed: true`; one still over 128 KB is not
  sent); agy prompts (they carry `tool`) and prompts that are themselves
  remote (their `id` has a `/`) are never sent on. The receiving core publishes a `prompts` peer event only
  when this node is a client and the sender an active member, with `from` set to the real sender.
- The client republishes them on its own local `prompts` topic (app tier) with qualified ids (`<node>/<id>`,
  decision 0012). `prompt.pending` is `{id: "<node>/<prompt>", sessionId: "<node>/<session>" or "", kind:
  "permission" | "question", toolName, summary, input, canAlwaysAllow: false, question, cwd, transcriptPath,
  createdMs, node: "<node id>", trimmed?: true, rowId?: "<node>/<row id>"}`: `rowId` (additive, left out when
  unknown) is the qualified id of the owner's session row, from the remote rows this client holds, whose
  transcript path equals the prompt's owner path or whose id or session id equals the prompt's `sessionId`
  (the app ties a prompt to its row by it; it works for rows that aren't followed); `trimmed` says the
  owner or this client cut `input`; `transcriptPath` is the mirror file of the session whose owner path the
  prompt named when a mirror exists, else `null`, never the owner's path; `canAlwaysAllow` is always `false`
  (below). `prompt.resolved` is `{id, sessionId, outcome, by, node, rowId?}` (`rowId` as the pending row had it). Everything from the peer is validated: ids
  are bare (no `/`, no control characters, at most 128 bytes), `kind` is `permission` or `question`, text is cut
  at 4096 characters, an `input` over 64 KB becomes `{}` (with `trimmed: true`) and a `question` over 128 KB, the owner's own row
  limit, drops the event, unknown
  fields are dropped, at most 50 prompts per node and 200 in all. The shaped row then gets the whole-row rule of
  `prompts.list` (over 128 KB: trimmed as above; still over: not published), and the client holds remote rows
  only up to 384 KiB in all (a new row past that is not published); the app's `prompts.list` fits local rows
  into 768 KiB minus what is held and then lists every held remote row, so every published row is listable.
  Each `prompt.pending` the client publishes is followed by its `prompt.resolved`, never the other way round. Each renewal (every 30 s, and the
  first one when the link comes up) the client also reads the owner's `prompts.list` (the same op, called as a
  node, so it never carries remote prompts), adds what it lacks and resolves (`by: "unlisted"`) what it held
  before the call that the owner no longer lists, so a lost `prompt.resolved` is repaired (skipped when the
  owner's rows sum to over 640 KiB, since its list may then have been cut at 768 KiB and a missing row may still be pending); a follow that
  succeeds after the 60 s lease has lapsed first drops that node's prompts (`by: "unfollowed"`). Each peer is
  asked on a thread of its own, one at a time, so a dead peer never delays the others' renewals. A
  node going offline, leaving, a lapsed follow, or the app detaching publishes `prompt.resolved {outcome:
  "pass", by: "offline" | "unfollowed"}` for each of that node's prompts and drops them.
- `prompts.list` on a client also carries the remote pending prompts (qualified, the shape above), after its
  own, for an app caller and never for a `ClientKind::Node` caller; the merged rows (its own first) go through the
  same size fit as the local list, so the reply stays within the socket's line cap.
- Answer one with `session.permission {id: "<node>/<prompt>", decision: "allow" | "deny", message?}` or
  `session.answer {id: "<node>/<prompt>", answers}`: the `id` field is routed to the owner with the bare id
  (app tier only, as every forwarded op), where the usual checks apply and it arrives as a `ClientKind::Node`
  app-origin call. `decision: "always"` from another node is refused with `bad_request` ("always can't be
  granted from another node; allow once, or answer on this machine"): it would write a permanent rule on a
  machine whose owner isn't at the keyboard.
- `prompt.resolved.by` (topic `prompts`, app tier) says who or what ended a prompt: `app` (an answer), `stopping`,
  `acting_off`, `timeout`, `no_app` or `hook_gone` on the node that owns it (a hook whose wait ended because its channel closed answers the hook with a pass and publishes no `prompt.resolved`); on a client's republished
  copy also `offline` (the node went offline or left), `unfollowed` (the app detached, the node stopped being a
  client or the 60 s follow lapsed) and `unlisted` (the owner's list no longer holds it). The `outcome` of
  those last three is `pass`.

### Remote sessions

- `sessions.list` on a client node (its own member record has `client: true`) also holds every linked member's
  rows, after its own. A remote row is the owner's `Agent` row with `id: "<node>/<id>"` (decision 0012), `host`
  the node id, `node: {id, name, online}` (additive; absent on a local row) and `transcriptPath` the mirror file
  on this machine once `cluster.follow` has made one, else `null`, never the owner's path. An offline node keeps
  its rows with `online: false`; a node that left the member list loses them. A Worker's list never carries
  another node's rows. A remote row must read as `Agent` (unknown fields are dropped), and its node comes only
  from the link that proved it, never from the row. Claude Code rows come in the default list and in
  `sessions.changed`; Codex, Antigravity and shell rows only with `tools: "all"`. `sessions.list {remote: "shell"}` (additive; anything else but `null` is `bad_request`) adds the linked members' shell rows to the default list and nothing else, for a client that shows them; the daemon then also sends `sessions.remote.shell` on topic `sessions` whenever that set changes (data: the whole current list of remote shell rows, `[]` once the last is gone; never sent while there are none and there never were). `remote` also takes `"codex"` (the linked members' Codex rows, `<node>/codex:<id>`, whose `transcriptPath` is the mirror like any remote row) or a list of the two, `["shell", "codex"]`; `sessions.remote.codex` is the same kind of event for the Codex rows. `sessions.changed` is unchanged.
- A shell job on this node is a row with `id: "shell:<job>"`, `tool: "shell"`, `host: "Shell"`,
  `target: {process: <pid>}`, `command` the command line, `name` its first line cut to 60 characters, `label`
  `Running`, `Done`, `Stopped` or `Failed` (`group` `working` or `completed`, `detail` the reason when there is
  one) and `transcriptPath` the job's log (0600 under `<data>/cluster/jobs/`, stdout and stderr together). Rows
  come with `tools: "all"` only; 50 are kept, finished ones dropped first. A shell row has no reply path.
- `cluster.follow {id}` (app tier) leases a mirror of one remote session's transcript for 10 minutes (`until` is
  now plus 600000 ms; at most 16 at once, and a 17th drops the lease renewed longest ago instead of being refused), renewed by calling it again. It is `failed` for a session this client
  doesn't list or one with no transcript, and `bad_request` for an id that isn't on another node. The mirror
  file grows by `node.tail` pulls (every 2 s, and when the owner announces a change) and stops at 256 MiB. Chat
  calls it while a remote session is open (a refusal is tried again after 5 s; it needs no acting switch, since it only copies a transcript here), the phone's `chat.get` at most once a minute per session and for its four newest chats.
- An op that takes a session id (`session.reply`, `.answer`, `.permission`, `.interrupt`, `.stop`, `codex.send`,
  `codex.stop`, `agy.send`, `agy.cancel`, `agy.permission`, `agy.conversation`, `shell.stop`) goes to the owner
  when the id is `<node>/<id>`, as the app tier only, never relayed twice; an unknown or offline node is an
  error, never a local fallback. The phone's bridge calls the daemon at the app tier, so its replies on a remote
  row go the same way; with no cluster attached the call is refused "`<node>` is not reachable from the phone
  yet". The phone's list holds remote Claude Code rows only, with `node: {id, name, online}` (additive).
  With this node's acting switch off, `shell.stop` (a local id too) and an app-tier `cluster.dispatch` that isn't a
  `delegate` answer `forbidden` with [`ACTING_OFF`], like the session ops above; `cluster.follow` and
  `cluster.return` don't, since they only copy into this Mac's own mirror and repository.

### Dispatch

`cluster.dispatch {node, key, ...}` starts a job on a node. Only the home dispatches: another member's call is
forwarded to it, and a non-home asked directly answers `forbidden` "`<name>` is primary now". `key` (at most 128
bytes) names the request: a second call with the same key starts no second job and answers the first one's
`{job, state, session, warning}` (the core's `job_reply`: no `qualified`; `warning` is the job's saved detail; a
delegate's repeat has no `exit`, `out` or `err`). With `code: "send"` the daemon sends the code (bundle,
`node.put`, `workspace.prepare`, the note under `<data>/cluster/workspaces/<job>.json`) before the core looks at the
key, so a repeat sends it again; the prepare finds the job's worktree and reuses it untouched.

- `tool: "claude"` takes `cwd` (absolute) and `model?` (becomes `--model`); `tool: "agy"` takes `cwd` and `text`
  (the first message, at most 64 KB); `tool: "codex"` takes `cwd`, `text` (the first message, at most 64 KB) and
  `model?`, `effort?` (the Worker checks them against its own Codex model list) and starts `codex.send
  {draft_folder, text, job}` on the node, which runs Codex under that machine's own login, sandbox and network
  setting; `tool: "shell"` takes `cwd` and `command` (at most 64 KB). A field another
  tool owns is `bad_request`. `session` in the reply is the session's id on that node and `qualified` its
  `<node>/<id>`; for a shell job it is `shell:<job>`. `state` is `dispatching`, `running`, `done`, `failed`,
  `interrupted` or `lost`.
- `code: "folder"` (default) uses `cwd` as it is on the node. `code: "send"` (app tier only; refused for a
  delegate, and a dispatch to this machine sends nothing) bundles the repository `cwd` is in, sends the unpushed
  commits to the node as `node.put` chunks, has it clone `origin` once and add a worktree on branch
  `notchling/<job>`, and starts the tool there (`cwd` becomes the worktree). Refused before anything is sent: a
  folder outside a repository, a repository with no commits or no `origin`, a detached HEAD, more than 256 MB of
  commits. `cluster.return {job}` later fetches the job's commits into `refs/heads/notchling/<node name slug>/<job>`
  of the local repository (the slug is the node's name lowercased, other characters turned to `-`; the reply's
  `node` is the name), never merging or forcing; it is `bad_request` for a job whose code wasn't sent and `failed`
  when that branch already holds other commits.
- `delegate: [args]` runs `notchling delegate` on the node (`delegate.run`, depth 1; `--write`, `--out`,
  `--prompt-file`, Codex and a timeout over 2100 s are refused; `--folder` is required). It is the only form an
  agent may send; anything else is `forbidden` "only the Notchling app starts that on another node". The node
  needs `acceptsDelegation` (`cluster.member.set`), else "`<name>` doesn't take delegated jobs". The call waits
  for the job (up to 36 minutes) and adds `{exit, out, err}` (each output at most 256 KB) to the body; the job
  is `done` on exit 0 and `failed` otherwise.
- `warning` is `null` or the one text `cluster::versions::compat` gives when the node's Notchling or tool
  version differs from the reference's; it never blocks. Refusals come back as errors with a text for the user:
  `forbidden` (not the primary, the app-only rule above), `bad_request` (arguments) and `failed` for the rest:
  "`<name>` is not a member", "was removed", "is not approved yet", "is offline", "hasn't reported its
  versions", a protocol or schema mismatch, a tool that isn't installed, and Claude Code on Linux ("isn't proven
  yet") or Windows.
- A Codex job with a non-empty `secrets` list is refused ("Codex jobs on another machine take no secrets") in the
  daemon and again in the core: a Worker can't hand a grant to a Codex job, since `codex.send` is not one of the
  start ops that note a job's grants. A Codex delegate (`delegate: ["codex", ...]`) is still refused ("Codex
  delegated jobs on another machine come in a later version"). A node without Codex, or where `codex login
  status` says signed out, is refused by `compat` ("Codex isn't installed on `<name>`", "Codex isn't signed in on
  `<name>`").
- Allow `cluster.dispatch` and `cluster.return` 300 s, `cluster.follow` and `shell.stop` 60 s (the app's
  `call_timeout`).
- A job's end reaches the home as a `jobs` peer event (`job.state {job, state, detail}`: done, failed or
  interrupted) from its node. `jobs` is not a local API topic. A Worker that restarts forgets its shell jobs and
  the home keeps them `running`; nothing marks a job `lost` yet.

### Node-only ops

These travel between nodes as calls and have no local API name: `ops::*` has no constant for them and the socket
answers them as an unknown op. The receiver checks the sender against `engine::cluster::policy::RULES` (the
sender's role, the origin's tier, the origin node equal to the sender; a pending or removed sender is refused)
and answers them before `Ops` (`cluster_switches`, `cluster_sessions`, `cluster_dispatch`, `cluster_blobs`,
`cluster_workspace`). A forwarded session op (above) is the same kind of call with the bare id.

| Op | Sent by (origin tier) | Args | Reply |
| --- | --- | --- | --- |
| `node.sessions` | a client or the home (node) | `{}` | the receiver's own `sessions.list {tools: "all"}` rows, never remote ones; a Worker never asks |
| `node.tail` | a client or the home (app) | `{id, from, gen?}` | `{data (base64), next, size, reset, gen}`; at most 512 KB a call, only a transcript a row of this node names |
| `node.follow` | a client or the home (app) | `{topic: "prompts"}` | `{following: true, topic, leaseMs: 60000}` |
| `node.switch.set` | the home (node or app) | `{switch: "acting" \| "bridge" \| "install", on}` | `{switch, on, applied}`; only with no app attached |
| `node.put` | the home (node), a client or the home (app) | `{transfer, offset, data (base64)}` | `{next}` |
| `node.put.end` | as `node.put` | `{transfer, sha256}` | `{size}`; the file is renamed in only when the hash matches |
| `workspace.prepare` | as `node.put` | `{job, facts, transfer}` | `{cwd, head}` |
| `workspace.return` | as `node.put` | `{job, from, nonce?}` | `{data (base64), next, size, done, nonce}`, plus `sha256` on the last chunk |
| `shell.run` | the home (node or app) | `{job, cwd, command}` | `{id: "shell:<job>", session, job, pid}`; the same job twice answers the first |
| `delegate.run` | the home (agent) | `{args, job}` | `{exit, out, err}` |
| `node.versions` | any member (node) | the sender's versions | `{}` |
| `node.load` | any member (node) | `{}` | `{cpu, memUsedMb, memTotalMb}` or `null` |
| `node.reach` | any member (node) | `{node}` | `{online: bool}`; whether this node's own link to `node` is up now. A Standby asks the others before it treats the primary as unreachable. |
| `cluster.record` | any member, to the home (node; app, from a client or the home, for a hide) | `{command}`: a `claim`, `touched`, `side_copy` or `hide_side_copy` command | `{changed}`; anything else is `bad_args`; relayed to the home from a member |
| `snap.offer` | the home (node), to a Can Be Master member | `{manifest}` | `{missing: [part], lengths: {path: length}}`: the parts the receiver still lacks and the transcript lengths it holds; refused from anyone but the primary, on the primary itself and on a machine that isn't Can Be Master |
| `snap.part` | as `snap.offer` | `{set, part, transfer}`, or `{set, part, files: [{rel, transfer}]}` for a folder | `{ok: true}`; the bytes came first by `node.put`, and the part is checked against the manifest's hash |
| `snap.commit` | as `snap.offer` | `{set}` | `{set, lengths}`; the set becomes current only when every part is there and checks, the receiver keeps the two newest, then sends `snap.ack` to the home |
| `snap.ack` | a Can Be Master member (node), to the home | `{set, lengths}` | `{ok: true}`; recorded only on the primary and only from an active Can Be Master Standby |
| `move.freeze`, `move.stop`, `move.switch`, `move.undo` | the home (node) | see the handover under `cluster_ops.rs` | as there |
| `move.resume` | the machine that handed over (node), to the new home | `{sessions: [id]}` | as there |

The session ops that are forwarded (`session.new`, `codex.send`, `agy.open`, `agy.send`, `session.stop`,
`codex.stop`, `agy.cancel`, `shell.stop`) are accepted from the home at node or app origin; `session.reply`,
`.answer`, `.permission`, `.interrupt`, `.stop`, `codex.send`, `.stop`, `agy.send`, `.cancel`, `.permission`,
`.conversation`, `prompts.list` and `shell.stop` from a client or the home at app origin. `cluster.dispatch`,
`cluster.member.set`, `cluster.remove` and `cluster.join.token` reach the home from a client at app origin (a Standby
or Worker without the app is refused a join token), and a delegate `cluster.dispatch` from any member to the home.

### Cluster secrets, logins and inbox mirrors

Cluster plan C ([decision XXXX](decisions/XXXX-cluster-secrets-and-logins.md)). `ClusterState.vault` is the vault node, the Mac whose Keychain holds the vault.
Only it, while it is the primary, releases a value. None of the ops below is served on the local socket
except where a tier is shown; the node-only ones come from another node's link and are checked by
`policy::RULES` first.

| Op | Sent by | Tier | Args | Reply |
| --- | --- | --- | --- | --- |
| `cluster.dispatch` | the app, or an agent | app, agent | adds `secrets: [name, …]` (at most 16, lowercased, no delegate job) | a job whose names the node doesn't allow is refused before it starts; one whose vault node isn't primary is refused with "`<vault node>` holds the vault; dispatch again when it is primary", and no job is made |
| `grant.attach` | this node's own core | node, local only | `{job, member, vaultName, vaultPrimary}` | `{delivered: [names]}` or `{waiting: reason}`; no other node can send it. The core fails the dispatch on `waiting` ("`<reason>`; dispatch again when it is primary") and revokes what was sent |
| `grant.revoke_job` | this node's own core | node, local only | `{job, node}` | best effort; asked at every end of a job; the vault node then sends `grant.revoke` |
| `grant.request` | a Worker's `vault.use`, for a running job | agent origin, to the vault node | `{job, names, command, folder}` | `{delivered: [names]}` or `{waiting: reason}`; the job must be on the sender and the sender must allow each name |
| `grant.deliver` | the vault node, while it is home | node | `{job, name, value, expiresMs}` | `{stored: name}`; `value` is the entry's environment as JSON (variable to string), at most 32 KiB |
| `grant.revoke` | the home or the vault node | node | `{job, names?}` | `{}`; no `names` removes every grant of the job |
| `login.deliver` | the vault node, while it is home | node | `{tool: "claude", value, expiresMs}` | `{stored: "claude"}`, or a refusal while the login is off in this build |
| `login.revoke` | the home or the vault node | node | `{}` | `{}`; deletes the Worker's login file |
| `node.inbox` | any member to the home and Can Be Master members | node | `{event: "changed", item}`, `{event: "removed", id}` or `{event: "sync", items}` | `{ok: true}` |
| `inbox.list` | a client (app) | app | `{}` | `{items: [Item], unread}`; on a client that isn't the home, its own items plus the home's, with the home's ids qualified `<node>/<id>` |
| `inbox.answer` | a client (app) | app | `{id, action, by?}` | an id of another node is forwarded to its owner, which takes the first answer only. `by` (`mac` or `phone`) is read only from a node-link caller; from anyone else it is ignored and the answer counts as `mac` |
| `vault.list`, `vault.save`, `vault.remove` | a client (app) | app | the same args plus `node` | with `node` set to the vault node's id, the call goes to that machine's vault; any other value is a bad request |

- A grant's value never appears in a reply, an event, the audit log or a `Debug` print. `grant.*` and
  `login.*` arguments print as `Args(<hidden>)`.
- `grant.deliver` does not wait for a job record. A Worker knows its jobs from its own daemon: a shell job
  from spawn to reap, a Claude or Antigravity job from its start op (`session.new` or `agy.send`).
  - A job the cluster state lists elsewhere or finished, or one that ended here, is refused.
  - A job that is live here is stored as live.
  - Any other job is accepted as pending. Its grant is stored and held for 8.5 minutes (`PENDING_MS`,
    the attach wait plus one call) from the first deliver, so the grant can arrive before the start op.
  - The start op makes a pending grant the job's own. A whole-job `grant.revoke` drops the hold. The
    janitor deletes a pending grant when its window has passed.
  - `expiresMs` is clamped to 12 hours from now, and a value it could not mask is refused.
- `grant.request` and a dispatch that names secrets wait up to 8 minutes (`ATTACH_CALL_MS`) for an
  Ask me first approval. The approval card is the inbox kind `secret_approval`, with Allow Once,
  Always Allow and Deny. The vault node's audit log records a release as `vault.secret_used` with the
  names, before the first send.
- A `vault.list`, `vault.save` or `vault.remove` with `node` never falls back to this machine's vault:
  with no cluster it says "this machine is in no cluster, so it has no other vault", with the vault
  node offline "The vault is on `<name>`, which is offline". Without `node`, or with `null`, the local
  vault answers. An agent-tier or node-tier caller is refused when it names `node`.
- `vault.use` on a Worker (a node in a cluster that is not the vault node) answers from the grants of
  the job that the caller's process belongs to. A caller outside every job's process tree gets
  "secret isn't available here: this command isn't part of a cluster job", and a machine whose cluster
  state hasn't loaded yet gets "secret isn't available yet: this machine's cluster is still loading".
  A process root is recorded for shell jobs only, so `vault.use` inside a Claude or Antigravity job on a
  Worker is refused. A request that has to wait for the vault node answers "secret isn't available yet:
  waiting for `<vault node>`, which holds the vault". A vault node that is not the primary usually answers "no job" instead, since its state has none of the Worker's jobs unless it dispatched the job itself. A dispatch that names secrets while another machine is primary is refused with "`<vault node>` holds the vault; dispatch again when it is primary".
- `cluster.status` members carry `secrets: {names, any}` and `versions.logins` (a map of tool to signed
  in, absent when the Worker could not tell). `node.versions` reports the logins: `codex` (from
  `codex login status`), `agy` (whether `~/.gemini/jetski-standalone-oauth-token` exists and is not empty, read as signed
  out on Linux and as unknown on a Mac, where the login may be in the Keychain, which is never read)
  and `claude` only while the cluster login is on, which it is not in this build (it means the cluster's
  Worker login, never the machine's own). The machine's own Claude Code login is `versions.own_logins`
  (additive, a map of tool to `true`, omitted when empty; older nodes ignore it): `claude` is `true` when
  `~/.claude.json` has a non-empty `oauthAccount` object, and the entry is left out otherwise, since a
  machine can run Claude Code without one. Only the profile is read, never a token or the Keychain, and it
  never affects dispatch. The probes
  run off the driver thread, at most every 10 minutes, with a 5 s limit per command, and never refresh a
  token. A tool known to be signed out (`false`) is refused at dispatch with "`<Tool>` isn't signed in on
  `<node>`".
- Inbox mirrors live in memory, are refilled by the owner's `sync` and are never written to the
  receiver's inbox file. A mirrored item keeps its owner's qualified id, drops its `open` form ticket
  and is cut to fixed lengths. A call with an id the sender doesn't own refuses the whole call.

## `codex_ops.rs`

Milestone 5's Codex ops (E6a): `codex.send`, `codex.stop` and `codex.delete` over the engine's
[`CodexRuns`]. App tier, recorded by the server like every app-tier op, and refused with
[`ACTING_OFF`] while the `acting` switch is off: every one of them starts `codex` or sends it a
signal.

| Op | Args | Reply |
| --- | --- | --- |
| `codex.send` | `{id \| draft_folder, text, model?, effort?, draft?}` | with `id` (an existing session): `{"id": "codex:<session>", "session", "state": "queued", "waiting": <position>, "outboxId"}` at once, the message saved in the Outbox; with `draft_folder` (a new session): `{"id": "codex:<session>", "session", "state": "started"}`, or `{"state": "starting", "draft"}` for a session Codex hasn't named within 4.5 s |
| `codex.stop` | `{id}` | `{"stopped": bool}`: SIGINT to the running turn; false when none runs |
| `codex.delete` | `{id}` | `{"deleted": true}`: stops the turn, drops what waits, runs `codex delete --force`; `{"deleted": false, "state": "deleting"}` when that takes over 4.5 s |

`codex.send {id}` saves the message in the Outbox like `session.send` and answers at once. The session's postman starts the turn when the session is idle (`Waits for the current turn` otherwise, in order) and counts the message Sent only when the process was started with the prompt; one cut after it started, by acting going off, is `unsure` ("May already be in"), and one that could not start waits. Its options (`model`, `effort`) are checked again when it is delivered. A draft's first message and `draft_folder` still start the session directly and are not an Outbox row; later messages are. `codex.send` is refused with `forbidden` while `acting` is off, as before; messages already saved wait.

`id` is a row id (`codex:<session>`). `draft_folder` starts a new session in that folder and
the reply comes once `thread.started` names it, or `starting` if that takes over 4.5 s (a call
is given up at 5 s); `draft` (`codex-new:<uuid>`) is the app's row for it, echoed in the late
events below. Events, on topic `tools`: `codex.turn {id, session, state: started | queued |
ended | failed, waiting?, error?}` and `session.changed {id, session, row}` ([`topics`]); the
ends of the jobs that outlast a reply are in `codex_slow.rs`.

What a caller may name is narrow, since whoever holds the app tier for a moment shouldn't be
able to point a sandboxed-but-writable agent anywhere or pass Codex options:

- a session must have a rollout under the Codex home (`delete` and `send` to a session that
  isn't running), and runs in the folder the rollout records, which must still exist;
- `draft_folder` is an absolute path to an existing folder that is neither `/` nor the home
  folder (the workspace-write sandbox makes the folder writable);
- `model` is a slug (letters, digits, `.`, `_`, `-`), `effort` a word, and an effort the
  model's cache entry doesn't list is refused; nothing else reaches Codex's command line, and a
  prompt that starts with `-` follows a `--`;
- a prompt is at most 100 KB, and at most eight turns run at once.

## `consent_ops.rs`

The consent request ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 1): an agent asks for the user's yes, the person answers on a card in the Inbox (on the Mac, or on a paired phone where the kind allows it), and the answer goes back to the command that waits. Rows live in the `consents` table in `notchling.db` (`engine/src/consent/`); `ConsentOps` (`consent_ops.rs`, `consent_wire.rs`, `consent_events.rs`) serves the ops below. A request is opened by the op that needs the yes, not by a `consent.*` op: `settings.set` on an `ask` key and `vault.request` take `consent: {reason?, key?, expiresInMs?}`, and their reply carries the request (the view below) with its id. The kinds today are `setting` (answered on the Mac or a phone, applied by the daemon) and `secret_request` (answered and applied on the Mac only). The `consent.*` ops are not behind the `acting` switch: they read or end a request that was already opened.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `consent.get` | agent | `{id, waitMs?}` | the request (below); `waitMs` (0 to 50000, default 0) holds the call until the request closes |
| `consent.mine` | agent | `{states?: ["waiting", ...]}` | `{requests: [request, ...]}`: this session's requests |
| `consent.cancel` | agent, acts | `{id}` | `{cancelled: true, state: "cancelled"}`, or `{cancelled: false, state}` when the request had already closed |
| `consent.list` | app, quiet | `{}` | `{requests: [request, ...]}`: open ones first, then closed, newest first, at most 200 |
| `consent.answer` | app (the Notchling app only) | `{consentId, decision: "allow" or "deny", parts?}` | `{answered: true, state, by: "mac"}`, or `{answered: false, state, by}` when another answer came first |
| `consent.opened` | app (the Notchling app only) | `{consentId}` | `{state}`: `opened` when this was the first sight of a waiting request, else the state as it is |

The request is `{id, kind, target, change, facts, parts?, partsAllowed?, state, answerOn, appliedBy, createdMs, expiresMs, answeredMs?, by?, usedMs?, session?, tool, verified, organization?, folder?, root?, scope: {once, session?, until}, result?, reason?}`. `state` is one of `waiting`, `opened` (the card or sheet was shown), `applying` (allowed, the write is running), `applied`, `failed`, `denied`, `expired`, `cancelled` (the agent withdrew it) or `withdrawn` (the daemon stopped first). `answerOn` is `mac` or `mac_or_phone`; `appliedBy` is `daemon` or `app`. The first answer wins: the store changes the row once, under its lock, and the Inbox item's responder only asks the store. The item is `consent:<id>:<raisedMs>`, its kind the request kind's own (`setting_change`, `secret_request`) or `consent`; a cluster peer whose versions lack the `inbox-consent` feature is sent a `consent` item as a `notice`, so an older peer keeps taking the rest of the sync. When the request is withdrawn after the Allow (the setting or secret changed before it was applied), the item turns from `answered` to `withdrawn`. A reply with `answered: false` says what happened to the request, never an error. A restart withdraws the requests that were `opened` or `applying`, expires the late ones and raises the `waiting` ones again.

An agent sees a verified request only from the session that asked for it (`session`, as the kernel vouches for it); a request from a caller the daemon could not vouch for (`verified: false`) is visible to any agent. The app tier sees all. A `plan` request (the Planner's plan card) is never visible to an agent: `consent.get` and `consent.cancel` of its id are `forbidden`, and no caller opens one through `consent.*` or any op, the daemon alone does. `consent.mine` is empty for a caller with no verified session. The `facts` are lines the card shows (words in `locales/en/consent.ftl`); the agent's `reason` is cut and never recorded in the Audit.

Limits. A verified session may have 3 requests waiting and open 10 an hour; after a Deny the same kind and target from that session waits 30 minutes. Plan cards sit in their own `daemon` bucket (10 waiting, 10 an hour, an end of up to 12 hours, a Deny without a note cools the same item 30 minutes) and are counted nowhere else, so they change none of these numbers. Every caller the daemon can't tie to a verified session counts in one shared `unverified` bucket, whatever program or app path it runs under: 1 waiting, 3 an hour, an end of at most 15 minutes, and a Deny of an unverified request cools the same kind and target for unverified callers only, never for a verified session (and a session's Deny never cools anyone else). This is an accepted limit: one unverified caller holding the waiting slot keeps every other unverified caller waiting, while verified sessions are never affected. A `key` belongs to its verified session, or for an unverified caller to that process itself (its pid and start time), never to the shared bucket: two unverified callers never share or take over each other's keys, and a caller whose start time can't be read gets no key match.

Errors:

- `bad_request` with the usage text when an argument is missing or of the wrong type (`consent.get takes {id, waitMs?}`, `consent.cancel takes {id}`, `consent.answer takes {consentId, decision: "allow" | "deny", parts?}`, `consent.opened takes {consentId}`). On the op that opens a request: reason `bad_value` for an end time outside 1 minute to 12 hours (15 minutes for a root caller), and `key_reused` when a `key` was used for a different request.
- `failed` "No such request." for an id that is not (or no longer) there; `failed` "Requests can't be saved right now." when the store cannot be written; `failed` with reason `busy` and `retryAfterMs` when too many requests wait or the same one was just denied; `failed` "the audit log can't be written" when the request cannot be committed to the Audit first (nothing is opened).
- `forbidden` with reason `other_session` ("Only the agent that asked can see this request.") for another session's verified request; `app_only` for `consent.list`, `consent.answer` and `consent.opened` from anything but the Notchling app, for an Allow of a request the Mac's app applies on its card, and for an Allow from a phone of a `mac`-only request; `needs_consent` when the app's use of a request finds it no longer waiting for the yes, meant for something else, or applied by the daemon.

The `notchling` commands (`consent_cli.rs`). Exit codes: 0 the request was applied, 1 failed or withdrawn, 2 bad arguments, 3 daemon not running, 4 refused, 5 denied or cancelled, 6 still waiting, 124 expired.

| Command | Op | Notes |
| --- | --- | --- |
| `notchling consent <id> [--wait] [--timeout <seconds>] [--json]` | `consent.get` | Without `--wait` it asks once. With it, it asks in slices of 25 s until the request closes or the timeout (default 900 s) passes, and survives a daemon restart. Exit 0 prints the request; any other exit reports a failure with reason `needs_consent`, `denied`, `cancelled`, `expired`, `withdrawn` or `failed`, and the request. |
| `notchling consents [--json]` | `consent.mine` | One line per request: `id  state  kind target`. |
| `notchling consent cancel <id> [--json]` | `consent.cancel` | Exit 1 with the request when it had already closed. |

Every `consent.cancel` is an `agent.called` event, and each step of a request (`asked`, `opened`, `allowed`, `denied`, `expired`, `cancelled`, `withdrawn`, `applied`, `failed`, `restored`) an `agent.consent` event ([log-kinds](log-kinds.md)); the Audit write comes before the effect.

## `control_ops.rs`

Session control (E11) as daemon ops: `engine::control`'s planners, run through the daemon's
[`notchling_engine::control::Launcher`]. App tier and behind the acting switch like every acting
op ([`crate::acting_ops`] checks both before these run).

| Op | Args | Reply |
| --- | --- | --- |
| `session.stop` | `{id}` | `{"stopped": true}`; a Notchling Agent row closes its host (`bad_request` reason `usage` when it isn't hosted) |
| `session.remove` | `{id}` | `{"removed": true}`; a Notchling Agent row first closes its idle host, and a working one is refused (`usage`, "That session is still running.") |
| `session.resume` | `{id}` | for a Notchling Agent row `{"resumed": true, "id"}`: the daemon opens a host that loads the session's transcript |
| `session.continue` | `{id, account?, model?, tool?}` | the same conversation on another account or model: `{jobId}` from `session.resume` with `config_dir` and `model`; from another tool, a new Claude Code session in the same folder that gets a handoff (first prompt, last reply, check `git status` and `git diff`), `{jobId, continuedFrom, handoff: true, messageQueued}`. Needs one of the three; `account` is `main` or a lane's name, account id or email |
| `session.new` | `{folder, config_dir?, flags?: ["--model", <an allowed model>], text?}` | `{"jobId": "6ce4c19c" or null}`; from a node (a cluster dispatch) `text` is the session's first message, queued on the new job like `session.send` (the outbox finds the job from its own files when the session list hasn't caught up, for up to 5 s), and the reply adds `messageQueued: bool` and, when it is false, `warning`; the home keeps the warning as the job's detail. Any other caller's `text` is ignored |
| `folder.trust` | `{folder, config_dir?}` | `{"trusted": true}` |
| `session.move` | `{id, to_config_dir}` | `{"jobId": ...}` |
| `session.command` | `{id, command, force?}` | `{"sent": true}`; for `/chrome` and `/chrome off` nothing is typed: `{"sent": false, "chrome": <the `session.chrome` reply>}` and the work runs in the daemon (`force: true` restarts past running background tasks, and past work it can't count) |

A Notchling Agent session is hosted by the daemon: `session.new` with `tool: "notchling"` (and `endpoint`, `model`, `mode`) starts `notchling agent acp` in the folder as a host the daemon keeps, and replies `{started: true, tool, folder, session: "notchling:<id>", endpoint, model, mode}`. `terminal: true` keeps the old path, a `.command` file opened in the user's terminal, and replies `{started: true}` with no session id. `session.stop`, `session.interrupt`, `session.remove` and `session.resume` act on a hosted row as above, and `session.changed` events carry its rows (chunks at most every 250 ms). With acting off no host starts and every host is closed. A host is closed after `agentIdleMinutes` with no turn, and all hosts are closed when the daemon stops. At a host's start the daemon releases the endpoint's Vault key to the host's environment (`NOTCHLING_AGENT_HOST_KEY`, `NOTCHLING_AGENT_HOST_KEY_ENTRY`, taken out of the environment by the host at once) without an approval card, even for an `ask` entry: picking the agent in New Session, or allowing an agent's start card, is the consent. The release needs the Vault switch on and is audited as a `vault.secret_used` event, `result` `given`, naming the entry, the folder and the command `notchling agent acp --endpoint <name>`; the key is in no event, log line or argument.

`config_dir` and `to_config_dir` name a lane by its folder (a `lanes.json` entry), or the main
login by `~/.claude` (or `null`, or left out); any other folder is refused. `session.new`
refused by Claude Code for an untrusted folder fails with Claude Code's words ("Workspace not
trusted"); `folder.trust` then a second `session.new` is the way on. `session.command` types a
slash command like a reply; one that opens a menu (`/plugin`, `/mcp`…) needs a visible terminal,
so it is refused here. `/chrome` and `/chrome off` (alone, with no words after) are caught first: any other text starting with `/chrome` is an ordinary message. A second `/chrome` with the other direction while one waits cancels the first. Only the app calls it (agents and the command line are refused). The daemon turns Chrome on or off for the job (it edits the job's `respawnFlags`, runs `claude respawn`, and checks `/chrome`'s own screen through an attach that types nothing over the box), so it never reaches the terminal as a reply.

What a caller may change is narrow, since whoever holds the app tier for a moment shouldn't be
able to widen what a session may do:

- `flags` is nothing, or exactly `--model <id>` with a model the catalog allows: the built-in
  ones plus what the tool lists live (`Catalog::is_allowed`, which sees through a `[1m]` or a
  date suffix). The user's `catalog.json` renames and prices models but never adds one.
  Anything else is refused, naming the allowed ids.
- `folder.trust` takes an absolute path to a folder that exists, isn't `/` or the home folder,
  and that `session.new` was refused as untrusted within the last [`TRUST_WINDOW`] (compared
  canonical). It trusts only what the user just tried to start a session in.

## `cost_ops.rs`

E8c in the daemon: `cost.summary`, the token cost over the transcripts. Agent tier, read only,
not switched: it reads transcripts and nothing else (and the account log, for the CLI's
account), and writes only the daemon's own cache.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.summary` | agent | `{range?: "7" or "30" or "all"}` (30 by default; the numbers 7 and 30 too) | see below |

```json
{"range": "30", "scanned": 1794150245.0, "scanning": false,
 "summary": {"days": [{"day": "2026-11-08", "cost": 1.5}], "today": 1.5, "week": 9.0, "month": 31.0,
            "models": [{"name": "Opus 5.5", "cost": 30.0}],
            "model_detail": [{"name": "Opus 5.5", "cost": 30.0, "percent": 96.8, "input": 1.0,
                              "output": 2.0, "cache_read": 3.0, "cache_write": 4.0}],
            "projects": [{"name": "notchling", "cost": 20.0}],
            "accounts": [{"id": "uuid:uuid", "cost": 25.0}],
            "channels": [{"name": "Claude Code", "cost": 30.0}],
            "channel_tokens": {"Claude Code": 123456.0},
            "unpriced": ["claude-new-9"], "borrowed": ["claude-fable-5-3"]},
 "by_account": {"uuid:uuid": {...same as summary...}}}
```

- Costs are dollars at API list prices. `week` and `today` are the same in every range;
  `month` is the range's total.
- The reply is what the last scan published. A scan starts on a thread when a request finds the
  last one 20 s old or none; `scanned` is when the last finished one began (`null` before the
  first) and `scanning` says one is running, so a client asks again a moment later.
- Prices come from the daemon's one catalog ([`crate::catalog_ops::CatalogService`]: the
  built-in data, with the override file `catalog.json` beside the socket laid over it).
  `unpriced` lists the models in the range that have no price: their tokens are counted and
  their dollars are 0, and the daemon logs each such id once per run ([`UnpricedLog`]).
  `borrowed` lists those newer than any the catalog knows, priced as the newest of their
  family. Both are sorted ids, once each.
- The lists are cut to 50 rows, and `by_account` is left out if the reply would pass 700 KB
  (a line is at most 1 MiB).

## `cost_report_ops.rs`

`cost.report`: the Cost Check over the usage ledger (`<data>/daemon/usage.db`, [`notchling_engine::cost::ledger`]). Agent tier, read only, not switched. It reads the ledger and writes only the ledger's own rows: it first reads any transcript bytes added since the last pass, for at most 20 s.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.report` | agent | `{days?: 1 to 30, plan?: "api" or "subscription" or "auto"}` (14 days, `auto` by default) | see below |

```json
{"complete": true, "scanned": 1795176000.0, "ledger_calls": 41207,
 "report": {"days": 14, "from": 1793966400.0, "to": 1795176000.0, "plan": "unknown", "money": "api_equivalent",
            "totals": {"calls": 127307, "tokens": 25100000000, "cost": 10800.0, "unpriced_calls": 0},
            "by_role": [{"key": "sub", "calls": 103000, "tokens": 1, "cost": 8155.0, "cost_share": 0.76, "token_share": 0.7}],
            "by_model": [{"key": "claude-opus-5-5", "calls": 52000, "tokens": 1, "cost": 6036.0, "cost_share": 0.56, "token_share": 0.4}],
            "cache": {"main": {"five_min": 0, "one_hour": 9, "mixed": 0, "unknown": 1}, "sub": {"five_min": 1500, "one_hour": 0, "mixed": 0, "unknown": 2}},
            "findings": [{"id": "premium_subagents", "saving": 850.0, "saving_share": 0.079, "tokens_avoided": null,
                          "evidence": [{"name": "runs", "value": 282.0}], "detail": {"target": "claude-sonnet-5-5"}}],
            "not_worth": [{"id": "main_effort", "saving": null, "saving_share": null, "tokens_avoided": null, "evidence": [], "detail": {}}],
            "unknown": [{"id": "cache_ttl", "count": 120}], "saving": 1500.0, "saving_share": 0.14,
            "guard": {"days": 14, "total": 5, "sessions": 3,
                      "rules": [{"rule": "poll", "count": 3, "sessions": 2}]}}}
```

- `guard` counts the PreToolUse guard's findings in the window. `rules` groups them by rule (`model`, `review`, `cap`, `read`, `tree`, `poll`, `size`), with the sessions each rule touched. `sessions` counts distinct sessions across all rules. The report includes findings from both `log` and `block` and prints the section when `total` is above zero.

- `findings` are ranked by `saving`, biggest first; a finding whose price is missing has `saving: null` and comes last. `not_worth` holds the levers under the bar (1% of spend or $5) and the ones already low. `saving` over all findings counts each call once: a call a finding claimed is skipped by the ones after it.
- Dollar amounts are API list prices. `money` is `"estimate"` for `plan: "api"` and `"api_equivalent"` otherwise; for a subscription a client leads with `saving_share` and `tokens_avoided`.
- A `null` is unknown, never zero: `totals.cost` is `null` when no call had a priced model; `unknown` lists what the transcripts could not tell (`price`, `cache_ttl`, `agent_type`, `effort`), each with a call count.
- `cache` counts main sessions and helper runs by the time their own `cache_creation` numbers show: `5m` or `1h` is read from `ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens`, `mixed` has both, `unknown` has no split to read. The check never assumes an hour.
- `complete` is `false` when the first reading of the transcripts hit the 20 s budget; ask again for the rest.

### The guard hook

`notchling hook --guard` runs locally without a daemon connection. Claude Code runs it on `PreToolUse` for `Bash|Read|Agent`, `SubagentStart` and `SubagentStop`. The hook reads `<data>/guard/policy.json` and queues one event per finding in `<data>/guard/spool/`. The daemon imports those events into the ledger's `guard_events` table and keeps them for 30 days. Each event contains the time, session and agent IDs, tool name, rule and action.

- `log` is the default. It records findings and exits quietly. `block` also prints one `PreToolUse` JSON response with `permissionDecision: "deny"` and a short `permissionDecisionReason` when a finding's action is `block`. `note` and `correct` findings are recorded at either level. Fable requires a `[hardest]` tag or an `up:` reason inside brackets. The hook exits 0 with no output on a missing or invalid policy, bad input, a lock failure or the 200 ms deadline.
- `install.apply` includes `guard_hooks` by default. It installs the guard when Claude Code is covered by the Cost Profile, has been Set Up and `costGuard` is `log` or `block`. The setting is app-only. With `off`, the policy is removed and `guard_hooks` removes Notchling's guard entries.
- `cost.setup.apply`, `cost.setup.undo` and `cost.profile.set` update the policy and ask `install.apply` for `guard_hooks`. When the `install` switch is off, the policy update still takes effect for any installed guard hook.

## `daemon_wiring.rs` and `every_session.rs`

`sessions.list` is the one op `Ops` answers itself (agent tier, read only, no switch).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `sessions.list` | agent | `{tools?: "claude" \| "all"}` | a bare list of rows (`Agent`, camelCase; `atPrompt: true` is present only on a Claude Code row whose turn may be over though its group says working or needs input, because background tasks or subagents run or it asked in text, and means the job file alone cannot say a turn is running: the daemon decides from the transcript before it types a reply). No argument, `{}` and `"claude"` give Claude Code's rows exactly as before. `"all"` adds Codex and Antigravity rows after them and puts `tool` (`claude`, `codex`, `antigravity`) on every row; any other `tools` is `bad_request`. `partial: true` beside `ok` still means the first read had not landed |

On a cluster client node the list also holds other nodes' rows (`<node>/<id>`, `host`, `node {id, name, online}`) and, with `tools: "all"`, shell job rows (`shell:<job>`, `tool: "shell"`); their shapes are under "Remote sessions" in `cluster_ops.rs`.

A row has `folderGone: true` only when this Mac no longer has the session's `cwd` (the folder was deleted or moved; checked at most every 5 s per folder, never for a remote row); `notchling sessions --json` prints it, and `session.reply` and `session.new` answer "This session's folder is gone: <path>" for such a row. The phone's bridge leaves it out.

A row has `worktreePath` (the job state's) only when the session ran EnterWorktree; `git.*` ops and Chat's Details Panel read there instead of `cwd`, and the folder is a known one. The phone's bridge leaves it out.

Codex rows are the 30 newest top-level rollouts under `<codex>/sessions` of the last 14 days (every age under a fixture root), without child rollouts (a first `session_meta` with `parent_thread_id` or `thread_source: "subagent"`); ids `codex:<thread>`. Antigravity rows are the summaries copy's top-level conversations of the last 14 days; ids `agy:<conversation>`. Both are cached 2 s, read only and need neither the bridge switch nor an app. `notchling sessions` and the phone's bridge (`Sources::foreign_rows`) ask for them; the app's session source and every other client keep the default. The `sessions` topic's events still carry Claude Code's rows only. The phone keeps `agy` as `Session.tool` on the wire. The phone's Antigravity rows take their working flag and chat read only: from the session open here, one another `agy` holds, or its own log (newest 512 KB, as `agy.conversation`; the phone protocol has no `truncated` field).

## `git_ops.rs`

What Chat's Details Panel, Changes panel and Branches panel show of a session's repository: `git.status`, `git.diff`, the three branch ops and `git.worktrees` and `git.branch_list`, over
`notchling_engine::git` and the engine's `control::Launcher`. App tier, read only, no switch:
the app never runs a process, so the daemon runs `git` for it (decision 0004). Every call is
refused (`forbidden`) unless `cwd` is absolute, has no `..`, and (after symlinks) is a known
session's folder or below one; the known folders are the session list's `cwd`s and `worktreePath`s, Antigravity's
rows and the last 14 days' (30 newest) Codex rollouts, read again only once the last read is 5 s
old (a refused `cwd` does not read them again). `git` runs in the canonical path that was
checked. A `path` is refused if it is empty, absolute, has a `..` or a NUL, goes through a link
that leaves the repository, or is not exactly one of the current changed files (no `.`, no
directory, not a file that is clean).

All seven ops are `OpSpec::APP_QUIET` (and `Home::Quiet`): a success is not recorded (the app asks every
5 s or 15 s, which would fill the log); a refusal or failure still is.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `git.status` | app | `{cwd}` | `{repo: false}` when `cwd` is in no repository; else `{repo: true, branch, head, detached, initial, upstream, ahead, behind, changes: [{path, status, from, added, removed}], changed_at?, truncated}` |
| `git.diff` | app | `{cwd, path}` | `{path, text, truncated, untracked}` |
| `git.branch_diff_stat` | app | `{cwd, base?, worktree?, ref?, pick?}` | `{repo: false}` when `cwd` is in no repository; else `{repo: true, includes_uncommitted: true, branch, head, detached, base, merge_base, files: [{path, status, from, added, removed, uncommitted}], added, removed, file_count, uncommitted_files, changed_at?, truncated}` |
| `git.branch_diff_file` | app | `{cwd, base, path, from?, worktree?, ref?}` | `{path, text, truncated, untracked}` |
| `git.branches` | app | `{cwd, worktree?}` | `{repo: false}`, or `{repo: true, current, default, remote_default, local: [name], truncated}` |
| `git.worktrees` | app | `{cwd, fresh?: [path]}` | `{repo: false}`, or `{repo: true, name, default, integration, fetched_at, no_worktree, truncated, worktrees: [{path, real, main, current, branch, head, detached, locked, missing, upstream, upstream_ahead, upstream_behind, upstream_gone, base, ahead, behind, unrelated, committed_at, work}]}` |
| `git.branch_list` | app | `{cwd}` | `{repo: false}`, or `{repo: true, name, default, integration, fetched_at, truncated, pending, branches: [{name, ref, local, remote, remote_only, on_github, is_base, worktree, head, detached, committed_at, subject, upstream, upstream_ahead, upstream_behind, upstream_gone, base, ahead, behind, unrelated, merged_into, lines, pending}]}` |

- `status` is one of `M`, `A`, `D`, `R`, `U` (unmerged) or `?` (untracked). `path` is relative to the
  repository's root, as `git` prints it, not to `cwd`; `from` is a rename's old path. `added` and
  `removed` are `null` for an untracked or binary file. `branch` is `null` while `detached`
  (then `head` is the short commit); `upstream`, `ahead` and `behind` are only set with an upstream.
  `initial` is a repository with no commit yet.
- `git.branch_diff_stat` compares the working tree with the merge base of `base` and `HEAD`, so it
  covers the branch's commits (`merge-base..HEAD`) plus uncommitted work: staged and unstaged
  changes to tracked files and untracked files (`includes_uncommitted` is always `true`; each file's
  `uncommitted` says whether it differs from `HEAD` or is untracked, and `uncommitted_files` counts
  them). `base` is optional: without it the base is `origin/HEAD`'s target, else `main`, else
  `master`, the first that shares history with `HEAD`; `base` and `merge_base` (7 characters) are
  `null`, with no files, for a repository with no commit or none of those. A given `base` must be a
  plain branch name (letters, digits and `._/+@-`, no leading `-`, no `..`, at most 200 characters)
  or the call is `forbidden`; one that is not a branch or has no common history is `failed` (`no
  such branch`, `no common history with that branch`). `status` is `M`, `A`, `D`, `R`, `U` or `?`
  (untracked); `from` is a rename's old path; `added` and `removed` are `null` for a binary file or
  an untracked one over 2 MB (untracked files are counted by reading them, at most 8 MB in all).
  Files are sorted by path, cut at 2,000 (`truncated`); `added`, `removed`, `file_count` and
  `uncommitted_files` count every file, cut or not. Renames are found (`-M`), so a renamed file is
  one `R` row.
- `git.branch_diff_file` is that file's patch against the merge base, with the `git.diff` limits
  (400 lines or 128 KB, `truncated`; an untracked file's patch is the whole file as added lines). A
  rename needs `from` (the row's old path) to show as a rename; without it the file shows as new.
  `base` is required and checked as above; `path` and `from` follow `git.diff`'s rules, and a
  `path` with no change against the base (and not untracked) is `forbidden` (`not a changed
  file`).
- `git.branches` lists the local branches (newest commit first, at most 200, `truncated`), the one
  checked out (`current`), `remote_default` (`origin/HEAD`'s target, only if it resolves) and
  `default`, the base the stat uses without a `base` (`remote_default`, else `main`, else
  `master`, only among the local branches).
- `status.changed_at` (ms, left out when nothing changed) is the newest modification time of the changed files that exist (one `symlink_metadata` each under the repository root, at most the 500 listed; the root is one `rev-parse --show-toplevel`, run only when there are changes). `git.branch_diff_stat` fills the same field.
- `git.branch_diff_stat` takes three more optional arguments, and without them nothing changes. `worktree` reads that worktree instead of `cwd`'s. `ref` reads one branch's committed work only: no `status`, no untracked file, `diff --name-status|--numstat -z -M <merge base> <ref> --`; the reply has `includes_uncommitted: false`, `branch` is the ref's name without `refs/heads/` or `refs/remotes/`, `detached` is `false`, `head` is its 7-character commit, and a `ref` with no base picked has no base and no files. `pick: "nearest"` (any other value is `bad_request`) uses the nearest base when no `base` is given, and the reply's `base` names it. `worktree` and `ref` together are `bad_request`. A stat with `pick: "nearest"` that used a nearest base (for `cwd`'s worktree or for `worktree`) stores its result as that worktree's `work`, so while the app asks every 5 s the session's own worktree is not read a second time by `git.worktrees` or `git.branch_list`. When `pick: "nearest"` finds no base, a branch with no candidate at all (it is the default or the integration branch) and one whose pick is still pending keep today's rule (`origin/HEAD`'s target, else `main`, else `master`), but a branch whose candidates are all unrelated has `base: null` and no files.
- `git.branch_diff_file` takes `worktree` or `ref` as `git.branch_diff_stat` does. With `ref`, `path` must be one of the files the stat lists for that ref and base (`not a changed file` otherwise), the patch is `diff <merge base> <ref> -- :(literal)<path>` and no untracked-file path exists. `git.branches` with `worktree` lists that worktree's branches.
- `git.worktrees` is for the Details Panel. `name` is the main checkout's folder name (the repository's folder for a bare one), `default` and `integration` are revs (`origin/main`, `agent-run-oss`; `null` when none), `fetched_at` is the modification time (ms) of `<common dir>/FETCH_HEAD`, `null` when there is none, and `no_worktree` is the count the "›" row shows: local branches and remote-tracking refs (a remote ref whose name, less its remote, is a local branch is dropped; `origin/HEAD` is skipped) that no worktree has checked out, without the default's own row. Each worktree is a non-bare entry of `git worktree list`, at most 50 (`truncated` also says refs were cut at 300): `path` as git lists it, `real` canonical, `main` the first entry, `current` the worktree that contains `cwd` (the longest path wins), `missing` that git calls it prunable (then no numbers), `head` 7 characters, `committed_at` the head commit's time (ms). `base`, `ahead` and `behind` are against the nearest base (a rev); `unrelated: true` with `base: null` is a branch that shares no history with any candidate. `work` is `{added, removed, files, uncommitted_files, changed_at, read_at}` as the stat counts the worktree (uncommitted included) from the daemon's cache, `null` until it was read; the current worktree's is always `null` (the app has it from `git.status` and the stat). A call reads working trees by this rule: worktrees with no `work` yet first (up to 4), else the stalest one older than 15 s, plus up to 2 of the `fresh` paths (an unknown path is ignored, not refused); no read starts more than 1.5 s after the call began, and the call waits for its reads at most that long, so a read that is still running finishes into the cache and the next call returns it.
- `git.branch_list` is for the Branches panel. One row per local branch, per remote-tracking ref that is no local branch's name, and per detached worktree (`name` `null`, `detached`, `head`). `name` has no remote (`agent/ask`), `remote` is the remote's name or `null`, `ref` is the full ref, `on_github` says the remote's host is `github.com`. `worktree` is `{path, real, main, current, missing, work}` or `null`, and the branch's missing `work` is read within the call's budget. `is_base` marks the default and the integration branch (the branch the main checkout is on, when it is not the default's short name); a base has no `base`, `merged_into` or `lines`. `merged_into` is the first of the integration branch and the default (as revs) that the branch is 0 ahead of, so a branch is never merged into itself; `lines` is `{added, removed, files}` of its committed work against `base`, `null` for a merged branch. A row with no candidate base (it carries the default's or the integration branch's own name) has `base: null` and neither `pending` nor `unrelated`; a row whose candidates all share no history with it has `base: null` and `unrelated: true`. `pending` on a row says its numbers are not computed yet; the reply's `pending` counts such rows. Line counts are computed for 1 s per call at most (the rest come back pending and the app asks again after 2 s), and counts that no snapshot fill covers (a branch whose upstream is another candidate, a prunable detached head) are counted within the same budget.
- The nearest base is one of the default, the integration branch and the branch's own upstream (when it has another name than the branch), never a rev with the branch's own short name; the one with the fewest commits ahead wins, then the fewest behind, then that order. `%(ahead-behind:<base commit>)` (one `for-each-ref` per base for every ref at once; `rev-list --left-right --count <base>...<head>` per branch when git is older than 2.41 and refuses the atom) prints counts even for histories with no common ancestor, so a pick that is not 0 ahead is confirmed before it is used: `diff --shortstat` exits 128 for no merge base in `git.branch_list`, and `merge-base <base> <head>` exits 1 before a worktree's work is read or a `pick: "nearest"` stat. An unrelated pair is remembered for good and the row is picked again without that candidate.
- Merged is read from the counts: a branch is merged into a base exactly when it is 0 ahead of it. The daemon runs neither `for-each-ref --merged` nor `merge-base --is-ancestor`.
- The daemon keeps in memory, per repository (keyed by its canonical common dir, dropped when not asked for 10 minutes): the worktree list with the remotes, the default and `fetched_at` (5 s), the numbers between two commits (`ahead`, `behind`, `lines`, keyed by the base's and the head's commit, so an entry is right forever; 2,000 entries, least recently used), each worktree's `work` with when it was read, and a detached head's commit facts. A second `git.branch_list` with unchanged heads runs no `diff` and no `rev-list`; a second `git.worktrees` inside 15 s runs no `status`. The lock covers the maps only, never a `git` run, and a read in flight is marked, so Details and Branches asking together do not read the same worktree twice.
- New arguments are checked against what `git` itself lists for `cwd`'s repository. `worktree` must be absolute, with no `..` or NUL, and canonicalize to exactly one of the non-bare, non-prunable paths of `git worktree list` (`forbidden`, `not a worktree of this repository`); `git` then runs in that canonical path. `ref` must pass `clean_ref`, start with `refs/heads/` or `refs/remotes/`, and be one of the refs `for-each-ref` lists (`forbidden`, `not a branch of this repository`); it is only ever passed as a revision before `--`, to `merge-base`, `rev-parse` and `diff`. A `base` and every rev handed to `git` is a 40-character commit from git's own output or a name that passed `clean_ref`.
- A remote's URL is parsed for its host (`github.com` or not) inside the engine's `Reader::remotes` and dropped there: it is in no reply, error, event or Audit line.
- `changes` is cut at 500 files and `truncated` says so. `diff.text` is cut at 400 lines or
  128 KB (a single line is cut on a character boundary), and an untracked file over 2 MB gives
  an empty `text` with `truncated: true`. An untracked file's diff is the whole file as added
  lines (`git diff --no-index /dev/null <path>`).
- Every read runs under `/usr/bin/sandbox-exec` with a profile that allows all but `process-exec*`
  and then allows exec of git's own binaries (the `xcrun --find git` target and the Command Line
  Tools' git, with their `libexec/git-core`, each only if it and every parent folder is owned by
  root and not writable by group or others). A filter, hook, fsmonitor or
  textconv program therefore cannot start whatever the repository's config says. Without
  `sandbox-exec`, without such a git, while the first resolution is still running (after 1 s), or if
  `sandbox-exec` refuses the profile, a call fails with `can't read this repo safely`
  and never runs unsandboxed; off macOS both ops answer `unimplemented`. An LFS file whose
  filter can't start may show as modified with a binary diff.
- Reads run no program of the repository: every command is `git --no-optional-locks -c
  core.fsmonitor=false -c core.hooksPath=/dev/null -c diff.external=` plus, for each filter
  driver `git config -z --get-regexp '^filter\.'` names (a read that runs nothing), `-c
  filter.<name>.clean=`, `smudge=`, `process=` and `required=false`. Then `status
  --porcelain=v2 --branch -z --untracked-files=all --ignore-submodules=all`, then `diff
  --numstat -z HEAD` (or `--cached` with no commit); the branch ops add `merge-base`, `symbolic-ref
  --quiet --short refs/remotes/origin/HEAD`, `for-each-ref`, `rev-parse --verify` and `diff
  --name-status|--numstat -z -M <merge base> --`, all of them reads; a diff is `diff --no-color --no-ext-diff
  --no-textconv --ignore-submodules=all HEAD -- :(literal)<path>`. Each command has a 3 s
  timeout, `LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`, `GIT_PAGER=cat`, and every other `GIT_*`
  variable of the daemon's environment is cleared. The launcher stops a command that writes
  more than 4 MB (a list) or 128 KB + 1 (a diff). Not a repository is told by `rev-parse
  --is-inside-work-tree` after a 128, never by the message. A timeout or any other failure
  answers `failed`.
- The `git` subcommands the seven ops may run are a fixed list: `config` (only `-z --get-regexp`), `status`, `diff`, `rev-parse`, `merge-base`, `symbolic-ref`, `for-each-ref`, `worktree` (only `list --porcelain -z`), `rev-list` and `log` (`-1`, for a detached head). `fetch`, `pull`, `push`, `remote`, `ls-remote`, `gc` and `worktree add|remove|prune|repair` never run: the view is as fresh as the last fetch you or an agent ran, and `fetched_at` says when that was. `git_ops_allowlist_tests.rs` runs every form of every op and fails on any other subcommand. Every diff carries `--no-color --no-ext-diff --no-textconv --ignore-submodules=all -M` and a trailing `--`.

## `hook_ops.rs`

The hook's side of [`ActingOps`]: `hook.request`, and who may make it.

The hook is who its process is. Its pid comes from the socket's peer credentials
([`Caller::pid`]), never from its arguments, and that process must descend from the Claude Code
process whose `sessions/<pid>.json` (in the main config folder or a lane's) holds the event's
`session_id`: the parent pids are walked with `proc_pidinfo` on macOS and `/proc/<pid>/stat` on
Linux ([`crate::hook::parent_pid`]). Anything else is `forbidden`, and `notchling hook` passes
on it. An agent inside that same session still descends from it; what this stops is a process
answering for a session it doesn't belong to, and a pid it names for itself.

`notchling hook --fence` is a second form with no op behind it: it asks no daemon and opens no socket. It reads the session
id from the event, reads `<data dir>/cluster/fence.json` and passes (prints nothing, exit 0), waits up to 20 s, or prints a
`PreToolUse` deny with the reason. No file passes; a file that exists but can't be read, or a session whose lease ran out
on this boot, waits and then denies. It is the sixth hook slot `install.apply` writes. Nothing writes `fence.json` yet, so it
always passes today.

## `install_ops.rs`

E13 in the daemon (Milestone 6): installing the hook entries into Claude Code's
`settings.json` and the `notchling-*` skills into Claude Code's, Codex's and Antigravity's
skills folders. Built and switched off, like `acting`: the `install` switch is off at every
start, and until the maintainer turns it on the Swift app owns both (decision 0011).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `install.plan` | agent, read | `{action?: "install" \| "remove", what?, with_swift_hooks?, node?}` | the envelope, `applied: false`; reads only, works with the switch off |
| `install.apply` | app | `{what?, with_swift_hooks?, node?, consentId?, parts?: {id: hash}}` | the envelope; `parts` is the hash each kept part had when the card was shown |
| `install.remove` | app | `{what?}` | the envelope |

`what` names the parts to act on; left out it is all of them. The names are `prompt_hooks`
(`PreToolUse` `AskUserQuestion` and `PermissionRequest` `*`, and the fence hook: `PreToolUse` `*` with the command
`notchling hook --fence`, timeout 30 s, which stops a cluster session's tool calls on a machine it moved away from;
it installs on every Mac, and outside a cluster it always passes), `page_hooks` (`PreToolUse`,
`PostToolUse` and `PostToolUseFailure` matching `Artifact`) and the skills' folder names
(`notchling-delegate`, `notchling-pages`, `notchling-settings` (Claude Code and Codex), and `notchling-vault` once the vault supplies it).

`node` (a node id) runs the call on that machine instead, with its own folders and its own `install` switch. Only the
primary forwards it, for the app tier, to an Active member; a `node` that is not a well-formed id is a bad request, never
a local run, and the node's own id runs locally. A node whose switch is off answers `applied: false`, `on: false` and
writes nothing. `install.remove` has no `node`.

Settings > Skills & Models lists the skills with `install.plan`. Reinstall Skills passes the
skill names in `what`. An individual Update passes the selected skill's `parts` and
`expectAfter` hashes. These calls leave the hooks alone and require the Install switch.
Show Changes sends `skillDiff: "<skill part id>"` to `install.plan` from the app tier.
A skill's `action` reads as `unchanged` (installed), `update` (out of date), `write`
(not installed) or `skip` (tool missing or folder left alone).

After the Install switch first comes on for a new build, the daemon updates installed
skills and hook entries whose fingerprints match. The `skillsAutoUpdate` setting controls
this behavior and defaults to true. After a startup check, `install.plan` and
`notchling install plan --json` can include an `autoUpdated` array in the reply. Each
entry is either `{kind: "skill", tool, name}` or `{kind: "hook", slot}`. The array
is empty if the check rewrote nothing. The report lasts for the daemon run.

The envelope:

```json
{"on": false, "applied": false,
 "message": "install is off: the Swift app owns hooks and skills until the maintainer turns this on",
 "backup": "/…/settings.json.notchling-backup-1794150245123",
 "plan": {"action": "install", "changed": true, "blocked": null,
   "hooks": {"file": "/…/settings.json", "state": "present", "read_only": false,
     "refused": null, "changed": true,
     "changes": ["add PreToolUse (AskUserQuestion): '/…/notchling' hook (timeout 300 s)"],
     "notes": ["the Swift app's hook is in PermissionRequest (*); it was not changed"],
     "present": [{"event": "PermissionRequest", "matcher": "*", "origin": "swift",
                  "command": "'/…/Notchling' --hook", "managed": false}]},
   "skills": [{"name": "notchling-pages", "tool": "claude", "path": "/…/skills/notchling-pages",
               "action": "write", "reason": null, "tool_missing": false, "error": null}]}}
```

- `message` is there while the switch is off (and `applied` is false, and nothing was written).
- `state` is `missing`, `empty`, `present`, or `refused` (with `refused` saying why: broken
  JSON, not an object, a dangling link, …). Planning a refused file is not an error.
- `blocked` is the reason an `install.apply` would be refused: the Swift app's `--hook` is
  still in the file, and two hooks must not both answer. `with_swift_hooks: true` goes ahead.
  Retirement rewrites the Swift entries (decision 0011), not this.
- `present` lists every `notchling hook` and Swift `--hook` entry in the file; `managed` is
  true for the ones in our places. Other hooks are never listed or changed.
- A failure (a refused file, a file that changed meanwhile, a write error) is code `failed`
  with a message; the file is then as it was. Nothing from the file reaches a message.

## `limits_ops.rs`

E8c in the daemon (Milestone 6): the limit watchers and their ops. Built and switched off.

While the `accounts` switch is off the watcher loop does nothing at all: it calls no source (so
no Keychain read, no usage request, no switch), runs no check and says nothing. The switch is
the daemon's [`SwitchFlag`], in memory only and off at every start; turning it off also drops
what the watchers last saw, so the first round after it comes back on syncs afresh. Everything
that reads or writes a login sits behind the traits in
[`notchling_engine::limits::sources`]; the daemon's implementations over the real stores are
[`crate::limits_sources`].

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `limits.status` | app | `{}` | see below |
| `limits.set_mode` | app | `{provider, mode?, switch_at?}` | `{"provider", "mode", "switch_at"}` |
| `limits.usage` | app | `{refresh?}` | each Claude Code account's limits, see [`crate::limits_usage`]; `renewals: {id: "renewing" \| "failed"}` (absent when empty) names a login in use that a Refresh asked Claude Code to renew |
| `cost.summary` | agent | `{range?}` | see [`crate::cost_ops`] |
| `cost.report` | agent | `{days?, plan?}` | see [`crate::cost_report_ops`] |

```json
{"accounts_on": false, "watching": false, "switch_at": 95,
 "providers": [{"id": "claude", "label": "Claude Code", "mode": "notifyAndSwitch",
                "modes": ["off", "notify", "notifyAndSwitch"], "default": "notifyAndSwitch",
                "registered": false, "active": "me@example.com" | null, "active_id": "acct-id" | null,
                "windows": [{"name": "5-hour", "percent": 41.0, "resets_at": 1794150245.0}],
                "last_switch": 1794150245.0 | null, "checked": 1794150245.0 | null}],
 "notices": [{"at": 1794150245.0, "text": "me@example.com is at 91% of its 5-hour limit."}]}
```

- `providers` are `claude`, `codex` and `antigravity`. `registered` says a store feeds that
  watcher; `active`, `active_id`, `windows`, `last_switch` and `checked` are what its last check saw (`null`
  or empty before one). `active_id` is the id of the account the numbers belong to (the same id as
  `accounts.list`'s `active`); a client shows `windows` only while it equals the account it calls in
  use, since a check runs every tick and an account can change in between. A Claude check that has
  nothing to read (the mode is `off`, no account is in use, the account in use is not in the saved
  list, or it just switched away) clears `active`, `active_id`, `windows` and `checked`;
  `last_switch` stays. `notices` are the last 20 things the watchers said, newest last.
- `limits.status` and `limits.set_mode` work while `accounts` is off: they read and write only
  the daemon's own memory and its own `daemon/limits` document in `<data>/notchling.db` (the modes and the switch
  point, under the Swift keys), never a login.
- `limits.set_mode` takes a `provider` and a `mode` (`off`, `notify`, `notifyAndSwitch`) or a
  `switch_at` (80 to 99, refused outside it) or both. Codex and Antigravity support all three modes.
- Every message the watchers say goes out as `limits.notice {"at", "text"}` on the `limits`
  topic (app tier), for the app to show.

## Delegate quota

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delegate.quota_status` | agent, read | `{tool, scope?, id?, pool?}` | With `id`, the progress object. With `pool: true` (any `tool`, Claude too), the list of every account a delegated job could use: `[{id, label, active, reachable, signedOut, session, week, hits, jobs, geminiJobs, resetsAt}]`, with `session` and `week` as percent used when known, `jobs` the delegated jobs live on that account (Claude: the daemon's job records; Codex and Antigravity: the `delegations` records whose `account` is this one), `geminiJobs` the live Antigravity jobs on a Gemini model and `resetsAt` the soonest reset among its limit bars. For Claude `reachable` means the account is turned on for delegated work; for Codex and Antigravity the active login is reachable, and so is another signed-in login when the provider's limit mode is Notify and Switch. Without `id` or `pool`, `{account, hits: [{model, expiresAt, out: {pool, what, resets_at}}]}` for the current login, or `null`. |
| `delegate.quota` | agent, acts | `{tool, scope?, account, model?, hit: {label, resetsIn?}}` or `{tool, scope?, account, model?, cleared: true}` or `{tool, scope?, account, model?, unmoved: true}` (the run was told to move but couldn't: the limit watcher then says the limit was reached, once; a hit with `noRoom` is said the same way) or `{tool: codex, scope, account, codexHome: prepare \| finish, nonce}` (stages the saved login of `account` in its private Codex home, or saves a renewed one back and removes it; see below) | `{id?, progress, cleared?, unmoved?}`, or `{ok}` for `codexHome` |

`tool` is `codex` or `agy`. Codex clients send the SHA-256 of the resolved Codex home as `scope` so a job using a different login folder cannot affect this daemon's accounts. The `account` is the opaque reference read before the job starts. The report contains the parsed label and optional reset delay in seconds. Progress is `{state: "pending" | "ignored"}`, `{state: "switched", account}` or `{state: "noRoom", tried: [account, ...]}`. Accounts are identified by opaque references in every agent reply.

The accounts switch and the provider's limit mode govern reports. Off ignores reports. Notify records the hit and raises a limit notice. Notify and Switch keeps the report pending while the tool is busy and uses the next watcher tick to try again. The watcher selects an eligible account using fresh usage data for the affected pool. Individual Antigravity hits block that model on the account. Shared quota and Codex credits block the corresponding pool. Hits are kept through the reported reset, or for five hours when the tool gives no reset.

Delegate retries once after a switch within the original job timeout. JSON results may include `retriedOn` or `triedAccounts`. The role picker uses the active account's recorded hits alongside the provider's usage snapshot.

## Delegate Claude account

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delegate.claude_account` | agent, acts | `{account?, config_dir?, timeout_secs?}` | `{id, email, configDir, job, reason}` or `{refused: {code, message, ask, command?}}` |
| `delegate.claude_started` | agent, acts | `{job, pid}` | `{ok}` |
| `delegate.claude_done` | agent, acts | `{job, model?, session?, tokens?, cost_usd?, ok?}` | `{notice}` |
`account` is an account id, an email or `auto` (the default). The daemon picks among the accounts the user turned on for delegated work (`delegateClaudeAccounts` in Settings, Delegation): `auto` takes the one with the most room left and skips the account of the asking session (`config_dir` is that session's `CLAUDE_CONFIG_DIR`) unless it is the only one on. `configDir` is the account's lane folder, opened if it has none, or `null` for the main login. An account that is off, unknown or signed out comes back as `refused` with `code` `switch_off`, `unknown_account` or `signed_out`; the CLI exits 4 with the `ask` text. The op refuses with `switch_off` too while the Claude delegation switch is off; only that refusal carries a `command`, an account refusal has none (the setting is the user's alone) and a signed-out account asks the user to sign in to it again. A lane that cannot be opened is an internal error. `job` is a 128-bit random id (`dj-` and 32 hex digits) for the in-flight job the daemon records in `delegate-claude-jobs.json`: account, lane name, start, deadline from `timeout_secs` (at most 7 days; the CLI refuses a longer `--timeout` for claude with exit 2), the asking process (`cli`, the socket peer's pid and start time) and, once reported, the `claude` child (`child`). A lane opened for a job is marked `temporary` in `lanes.json` itself, so a crash between opening it and recording the job cannot leave an unowned lane; a lane that was there before, or one the user switched to another account, is never temporary and never closed. A temporary lane is closed (its login saved back first) only when no job on it is live: a job is live while its CLI runs (same pid and start time) or while its child or anything left in the child's process group runs, whatever the deadline. A job ends when it is not live and its child was reported or it said it was done; a job whose CLI died before naming its child waits until its deadline plus five minutes, since that child may still run. Job records go only after their lane closed (a record that could not be removed then is dropped by the next sweep, since its lane is gone); a close that fails is logged as a failed `lane.changed` and tried again after 1 minute, doubling up to 6 hours. The sweep runs at daemon start, on each limits tick (every 10 s) and at each `delegate.claude_account`, `delegate.claude_done`, and never while the accounts switch is off. A temporary lane with no live job is closed by it. The limit watcher's automatic switch waits while a live job runs on the main login; a manual switch does not.

`delegate.claude_started` is sent by the CLI right after it starts `claude`, with the child's `pid`; it is taken only from the process that got the job (the same socket peer pid) and only for a pid whose parent is that process. If the call fails, the CLI stops the child before it uses the account and reports the job done.

`delegate.claude_done` is sent when a job ends and takes the `job` id from `delegate.claude_account`; an unknown or finished job, or a call from any process but the one that got the job, is refused, the account and email come from the job record, and `tokens`, `cost_usd`, `model` and `session` are clamped. The daemon appends it to `delegate-claude-log.jsonl` in the data folder (one line per job, with the account, model, tokens and cost, which the cost ledger has no column for; it keeps its last 10,000 lines once it passes 5 MB), saves the lane's login back to the account's saved login so a refreshed token is not lost, and raises one Inbox notice per account per local day (`notice` is true when it did). Each call also shows in Activity as the op was called.

## Delegate Antigravity account

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delegate.agy_account` | agent, acts | `{account, model?}` | `{active: true, email}`, `{active: false, id, email, home, claim}` or `{refused: {code, message, ask}}` |
| `delegate.agy_done` | agent, acts | `{id, claim, reading?}` | `{ok: true, trace}` or `{ok: false, code}`; with `reading: true` `{ok}` |

`delegate agy --account <id|email|auto>` asks `delegate.agy_account` for a login. `account` is a saved Antigravity login's id or email, or `auto`, which ranks every login of the organization by the room left in the `model`'s pool (inactive logins count as reachable here, since a run does not need a switch; logins that are off, signed out or claimed by another job are skipped). When the pick is the active login the reply is `{active: true}` and the job runs as before. For any other login the daemon claims it (one job per login; a limits check and a switch to it are refused while it is claimed), stages its saved token in a private home (`<data>/agy-delegate/<random>/home`, the same layout as the limits check uses) and answers `home`; the CLI runs `agy` with `HOME` there and points the media folder and the trusted-workspaces file at the copy: the private settings start as a copy of the real `settings.json` and the folder is trusted there (when Claude Code trusts it), never in the real file. `claim` is a 128-bit random token only the claiming CLI holds. The claim is refused (`code` from the limits check: `active`, `in_use`, `busy`, `agy_not_isolated`, `sign_in`, `no_agy`, `wrong_account`, `failed`) while the login is the active one or has the active one's email, while any `agy` started since the login was last left runs or the Antigravity app or a language server is open, unless each of them reports another login, and unless this `agy` binary and version were proven to leave the live login alone (`agy-isolation.json`, written by the limits check). A pick by name refuses `unknown_account`, `account_off` (off in `delegateAgyAccounts`), `signed_out` and `busy` (claimed by another job; there is no fallback to another login); `auto` refuses `limit_reached` when no login has room. Every refusal exits 4. `--write` jobs take `--account` too: the job's folder is writable as usual, and the CLI keeps `RUSTUP_HOME` on the real home (unless already set) and gives the private home its own `CARGO_HOME` whose `registry` and `git` folders link to the caches of the user's cargo home (`CARGO_HOME` when set, else `~/.cargo`) (never its `credentials.toml` or `config.toml`), and never hands over git's or `gh`'s credentials: `GIT_CONFIG_GLOBAL` points at a `.gitconfig` in the private home holding only the user's `user.name` and `user.email`, and `GH_CONFIG_DIR` at an empty folder there; the private home stays private. A run on another login never switches the active one on a limit. The CLI sends its `pid` and a `lease` in seconds (the job's timeout plus 300) and may send `skip`, a list of ids or emails `auto` must not pick. When a run on `auto` hits its limit, the CLI settles that login and asks again with the logins it tried in `skip`, prints `Antigravity hit its limit on <from>; moving to <to>.` and runs the job again with the time left, at most 3 runs; a named login, or `auto` with no login left, stops with exit 7 (`busy`).

`delegate.agy_done` with `reading: true` asks the claim's live `agy` for its usage (Antigravity's own numbers, no token renewed) and stores it for that login; the claim stays.

`delegate.quota` with `codexHome` (Codex, accounts switch on, `scope` naming this daemon's Codex home) works only for a run that holds the seat: the CLI takes the seat's lock (`codex-delegates/<account>/`, 0700) for the whole run, writes `delegate.request` there as `prepare:<nonce>` or `finish:<nonce>` with a fresh nonce per run, then calls the op with the same `nonce`. Under the store's own lock the daemon checks that the file says exactly that, that the seat's lock is held, and for `finish` that the nonce is the one `prepare` recorded, so a late call from an earlier run never touches a later run's login. `prepare` is refused for the login the shared Codex home holds, for a login not reachable in the pool, and while a `codex` process (also one run through `node`, a shell wrapper or the Codex app) that started before the shared home moved away from that login still runs; when that move isn't known (no move history yet, or the shared home changed outside Notchling), every such process that started before the daemon saw the change counts; an unusable private login is replaced by the saved one. `finish` saves a renewed login back to the saved item; the private login is removed by the next Codex sync once the seat's lock is free and no process uses the seat, since a child the run left behind may still hold the lock and the login. Leftover private logins are saved back and removed on every Codex sync (also at daemon start) and removed when the account is removed; the shared login is never switched to a login whose seat is locked. The request is bound to the run (seat lock, nonce, a folder only this user can write), not to a delegate job id: the CLI runs outside the daemon and no job id reaches the op.

`delegate.agy_done` is sent when the job ends and takes the claimed `id` and its `claim`; a wrong `claim` is refused (`forbidden`) and the claim stays. The daemon reads the token files in the private home and deletes it. The live login changing during the job is normal (the user's own agy may rotate its token, or the user may switch) and only noted as `live_unchanged: false`; only the job's own login showing up as the live one answers `{ok: false, code: "live_changed"}` and stops limits checks for inactive logins until the daemon restarts; a refresh token the job rotated is still saved to that login's saved item first, so it never keeps a dead one. Otherwise a rotated refresh token is written back only while the login is still inactive. Either way it goes only to that login's saved item, only when the files still name the same account and the saved item is unchanged; the live login is never written. The `claim` comes from the system's secure random source; if that fails the claim is refused (`failed`). `trace` carries the same flags as a limits check's trace and never a token. Before it releases a claim, also when a rerun on the next login cannot start, the CLI copies the run's files (only the `brain`, `conversations` and `logs` folders of the private `antigravity-cli` folder) to the real Antigravity folder, so `--session` follow-ups, Chat and the cost ledger find them: each file is written to a random temporary name in its folder and linked into place only when complete (an existing file is replaced, by a rename, only when the run's copy is newer and differs, so a conversation the run continued goes back whole; a newer copy in the real folder and a symbolic link are left alone, the temporary file always removed, and one of ours left by an earlier run over 10 minutes ago is removed), the source is opened without following links, and a symbolic link in place of any folder below the real Antigravity folder, at any depth, stops that file's copy; the other folders are still copied and every error is printed. Every `delegate.agy_account` and `delegate.agy_done` call first frees any claim whose `pid` is gone (a pid counts only with the start time the daemon read when it was claimed, so a reused pid is not the job), or, only for a claim sent without a `pid`, whose lease ran out (a Mac that slept or a clock that jumped never frees a live claim), settled like a release (a rotated token written back to the saved item); a claim without either stays until the daemon restarts. The run starts its `agy` in its own process group, so a timeout or a stop kills the whole group (its builds and tests too), and notes its pid and start time in `agy.pids` beside the private home; a run whose process can't be noted is stopped at once. While a noted process or its group runs the claim and its home are kept (a release answers `busy`). When settling fails, or a rotated refresh token could not be saved, the claim and its home are kept so the token isn't lost, `delegate.agy_done` answers `{ok: false, code}`, and the next call tries again; once the job's processes are gone, a claim whose saved item no longer matches what it started from (the user signed in again) is freed and its token dropped, a claim whose home holds a rotated refresh token is never dropped for any other failure (a Keychain error may pass), and any other failure is given up 30 minutes after it first failed. The private homes are swept at daemon start.

## `organizations_ops.rs`

What Settings > Organizations shows and changes, over `notchling_engine::organizations` (the `organizations`
document in `notchling.db`). Every op is app tier, so an agent can't list folders, create, change or delete an
organization (the design's reduced agent-tier `organizations.list` waits for the phase that needs it). No
switch. The two reads are `OpSpec::APP_QUIET` (the page asks on open, after each edit and while a folder is
typed); the five edits are `OpSpec::APP` and recorded as `op.called`. The registry is opened read only here, so
no op migrates a machines file.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `organizations.list` | app, quiet | `{}` | `{organizations: [{id, name, githubOwner, color, folders, personal, counts: {accounts, secrets, machines}}], colors, onlyPersonal, unreadable}` |
| `organizations.create` | app | `{name, color?, githubOwner?}` | `{id}`; with only Personal it first marks every account and secret as Personal's (machines without a mark already count as Personal) |
| `organizations.rename` | app | `{id, name}` | `{}` |
| `organizations.color.set` | app | `{id, color}` | `{}` |
| `organizations.folders.set` | app | `{id, folders: [path]}` | `{folders}`, the folders as stored |
| `organizations.folders.preview` | app, quiet | `{id, folders: [path]}` | `{folders, problem, problemText, overlaps: [{folder, organization, other, relation}], moved: [{folder, from, to}]}`; writes nothing |
| `organizations.delete` | app | `{id}` | `{}` |

- Personal first, then the others in their `order`. `colors` is the closed list a colour must come from
  (`organizations::COLORS`: grey, orange, yellow, lime, teal, blue, purple, pink, red); a colour already stored
  that isn't in it still reads, and only a new choice is checked. `unreadable` is `null`, or why the document
  can't be read: the list then shows Personal alone and every edit answers `failed` with `data.kind` `unreadable`
  and writes nothing.
- A refused edit is `bad_request` with a plain `message` and `data: {problems: [{kind, ...}]}`; `kind` is one of
  `name_empty`, `name_too_long`, `name_taken {name}`, `id_unknown {id}`, `color_invalid {color}`,
  `folder_invalid {folder}`, `folder_taken {folder, by}`, `personal_not_deletable` and
  `not_empty {counts: {accounts, secrets, machines}}`. The app words these from its own messages, never from
  `message`.
- `folders` are full paths or start with `~/`; they are normalized (`~/work/./x/` is `~/work/x`), a folder can
  belong to one organization only (same real folder, case folded where the disk folds it), and a folder inside
  another organization's folder is allowed: the longest match wins. The preview's `overlaps` say `inside` (the
  folder lies in the other's) or `contains`; `moved` lists the sessions the daemon knows whose organization
  would change, with the organization ids before and after.
- Delete is refused for Personal and for an organization that still holds an account, a secret or a machine,
  counted inside one transaction with the removal.

## `reads_ops.rs`

The organization-scoped and public reads of the agents-first design (section 8), served by `ReadsOps`, with the
`notchling inbox|accounts|limits|orgs|search|switches|awake|versions|roles` commands (`reads_cli.rs`). All are
`OpSpec::AGENT_READ`: no switch, never recorded as `op.called`. A reply names an organization only for a caller
whose session the daemon verified; a shell, an unverified caller and an app-less peer get the empty answer below
with `reason: "no_session"` and are never taken for Personal. Never in a reply: a token, a secret, a full email
(`a***@e***.com`), another organization's folders, Inbox text or accounts, or another session's text.

| Op | Args | Reply |
| --- | --- | --- |
| `inbox.mine` | `{}` | `{own: [{id, kind, state, title, detail, createdMs, outcome?: {state, reason?, atMs}, place?: {machine, machineName, session, sessionName, branch}}], organization: [{kind, state, title}], otherOrganizations}`: `own` is this session's items in full; `organization` the other sessions' items of the same organization without detail; others only counted |
| `accounts.summary` | `{}` | `{organization, tools: {claude\|codex\|agy: [{id, name (masked), organization, active, plan, needsLogin}]}}`, this organization's accounts only; each `claude` row also has `lane` (the opaque `lane-` id of the lane the account is in, or null). An account is listed only when the `Organizations` listing for its tool names it and its owner resolves as known, so a closed view, an unlisted account or an organization id the document does not know leaves the row out, and a row with no organization field is Personal by design;  `id` is `acct-` and 16 hex digits of HMAC-SHA256 over the provider and the raw id under a random 32-byte key made on first use in `<data>/daemon/account-id.key` (0600, written atomically, made again when missing or not 32 bytes), so no one without the file can confirm a guessed email |
| `limits.summary` | `{tool?, pool?, raw?, scope?}` | `{organization, tools: {claude\|codex\|agy: {usable, reason, fetched, ageSecs, pools: [{name, usable, reason, windows: [{label, percent, resetsAt, projected?: true}], worst?}], hits: [{account, label, resetsAt, model, pool}], accounts?: [{account, name, active, off, reachable, signedOut, fetched, pools: [{name, windows: [{label, percent, resetsAt}]}]}]}}}`, where `hits[]` lists the stored delegate hits of the caller's organization for every tool (`model` is null when the hit covers the whole pool; `account` is opaque) and `accounts[]` (codex and agy) lists every login of the caller's organization with the last reading Notchling stored for it, per pool (`name` is the masked email, `fetched` null when none is stored, `off` and `reachable` as in `delegate.quota_status` with `pool`; Codex logins only for a caller whose `scope` names this daemon's Codex home, as `delegate.quota_status`; no provider is called and no token refreshed); with `tool` also `tool` (that entry) and with `pool` also `pool` (the pool named it, else the only pool whose name contains it; `{usable: false, reason: unknown_pool | ambiguous_pool, pools}` for none or several, and with `tool` unknown `{usable: false, reason: unknown_tool, tools}`) |
| `limits.recheck` | `{tool: codex\|agy}` | `{tool, fetchedAt, cleared: [{account, model, pool}], kept: [{account, model, pool, resetsAt, reason}]}`. Agent tier. Takes a fresh reading for the tool's account in use (the same source as `limits.summary`, never a direct provider call) and clears each stored delegate hit whose pool has room in a reading fetched after the hit; a hit on an account not in use is kept with `reason: not_in_use`. Accounts are opaque and limited to the caller's organization. Once a minute per tool: otherwise `failed` reason `busy` with `retryAfterMs`. `tool` other than codex or agy is `bad_request` reason `unknown_tool` |
| `organizations.mine` | `{}` | `{organization: {id, name, color, folders, personal}, others}` |
| `sessions.history` | `{limit?, before?}` | the sessions the Chat Sidebar hides, for a verified agent session, from its own organization only and the last 14 days like `search.query`: `{sessions: [{kind, id, title, folder, configDir, modifiedMs}], next, organization, masked: true, window_days: 14}`. `kind` `ended` is a session the daemon kept for 24 hours after it exited (read from the session list), `past` is an older Claude Code transcript found by a stat of `projects/*/*.jsonl` in `~/.claude` and each lane's config folder (sidechain files and empty files are left out, a session that is a live row is never listed, the title is the custom title, else the summary, else the first prompt cut to one line, read from the file's head and tail only and cached by path and modified time). Ended rows come first, then past rows newest first. `limit` is 1 to 100 (default 30); `next` is a cursor to pass as `before` for the following page, `null` at the end; a `before` that is not a cursor is a bad request. Titles are masked as `search.query`. No verified session: `reason: no_session` and `sessions: []` |
| `sessions.message` | `{id, message, format?: "markdown" \| "html"}` | one message of a Claude Code session, for a verified agent session, from its own organization only: `{session, organization, message: {id, role: "user" \| "assistant", number, at}, format, text, masked}`. `id` is a row id from `sessions.list` (or its `resumeSessionId`); `message` is a message id, its 1-based `number` among the session's user and assistant messages, `last` (the latest answer) or `last-user`; `format` is `markdown` (default; the message as written, with a user message's pasted text put back in) or `html` (the same `notchling_engine::markdown::html::to_html` that Chat's Copy puts on the pasteboard as `public.html`). `text` is masked as `search.query` unless the session is the caller's own (`masked: false`). A session of another organization, or none, is `bad_request` reason `no_session_found` (the same answer for both); no transcript is `no_transcript`; no such message is `no_message`; a missing `id` or `message`, or another `format`, is `usage`. No verified session: `reason: no_session`. Codex and Antigravity rows have no transcript here and answer `no_transcript`. A quiet read (not in the audit) |
| `search.query` | `{text, kind?, since?, limit?, corpora?, filter?, mode?}` | the search reply for a verified agent session, cut to its own organization: a page is placed by its `cwd` (an absolute folder an organization claims, else Personal), then by its `source` when `cwd` is missing (an older page); a page that neither places is dropped unless Personal is the only organization. A session is kept when its folder is in the organization and it was modified in the last 14 days. The cut runs before `limit`. Snippets, session titles, page titles and the page `account` are masked (emails as `c***@p***.com`, token shapes as a known prefix and `***`) and `highlights` are moved to match. A page also matches by the words in its body (the page text without scripts, styles and `data:` URLs): such a row has `snippet` and `highlights`, masked like a session's, and a body hit of a page the caller cannot reach is dropped like a title hit. Also `organization`, `masked: true` and `window_days: 14`; `kind` is `pages` or `sessions`; `since` is epoch seconds or text (`30m`, `24h`, `7d`, `2026-11-01`) and cuts pages by `updated` and sessions by `modified`. No verified session: `reason: no_session` and empty lists. `mode` is `text` (default), `hybrid` or `semantic`: hybrid fuses the text list with the meaning lists (Granite and the static table) by reciprocal rank (k 60) with a small recency bonus, a query that looks exact (an id, a path, a quoted phrase) stays text only, and a meaning-only hit is held to half the cap while the text list has 5 or more; a row then has `match` (`text`, `semantic` or `both`); the reply has `semantic: {state, coverage: {chunks, vectors}}` (`state` is `off`, `no_model`, `warming`, `indexing`, `ready` or `paused`), `settings: [{id, score}]` when `corpora` asks for `settings`, and `truncated: true` when a cap cut the list. Masking applies to semantic rows as to text rows |
| `embed.status` | `{}` | the meaning index: `state`, `models` (`id`, `present`, `verified`: always false for now, reserved), `fetch`, `paused`, `budget` (`cpu_ms`, `wall_ms`, `paused`: `no`, `user`, `low_power` or `thermal`), `error`, and for the app `corpora` (`corpus`, `docs`, `chunks`, `embedded` by model), `backlog`, `stored`; never text. A verified agent session gets the same without the counts (they span every organization) and with its `organization`; a shell or an unverified peer gets `{"reason": "no_session"}` |
| `search.facets` | `{corpus, name, prefix?, limit?}` | the values a facet can take for a search filter, for a verified agent session, from its own organization only: `corpus` is a search category id (`sessions`, `pages`); `name` is `tool`, `project`, `account`, `section`, `owner`, `kind` or `state`; `prefix` keeps the values whose label or value starts with it, case-folded; `limit` is 1 to 100 (default 20). Each value has `value`, a `label` (a `project` shows its last folder part) and a `count`, most used first. `account` and `owner` values are masked like `search.query`. A corpus that is off in Settings is in `disabled`, one that has no such facet or no index in `dropped`. No verified session: `reason: no_session` and no values |
| `pages.list` | `{}` | the saved pages of the caller's organization, placed as for `search.query`; no verified session: `reason: no_session` and no pages |
| `pages.find` | `{query}` | the pages of the caller's organization that match, placed as for `search.query`; a page of another organization is never found by its link or id |

- `projected: true` marks an Antigravity window whose reset time has passed since the reading: it counts as 0% used until the next read, and `resetsAt` is null. It is absent for a measured window. A stale Antigravity reading (`reason: stale`) lists only its projected windows. `ageSecs` is how old the reading is. Bots never count a projected window: a reading with only projected windows is not usable for a bot.
- `usable` follows the delegate fail-fast rule: a pool at `FULL_AT` (95) percent or more is full, and a reading
  older than `MAX_AGE_SECS` (3 hours) is `stale`. `reason` is `credits_out` (Codex credits spent),
  `limit_reached`, `pool_full`, `signed_out` or `stale`; Antigravity is unusable only when every pool is full.
  A stale Antigravity reading is unknown, not full: it stays `usable: true` with `reason: "stale"` and its pools
  show no windows (Codex and Claude stay unusable when stale). Bots do not use that fail-open: they read a stale
  Antigravity as unusable and keep their "unreadable" notice.
  No reading yet counts as usable. A tool whose active account belongs to another organization reports
  `usable: null`, `reason: "other_organization"`.
- A pool with windows includes its highest-percentage window as `worst`, with `label`, `percent`, and `resetsAt`.
  For Claude, `windows` and `worst` include per-model limits for display. Claude readiness uses account-wide windows.
- `notchling limits --tool claude --raw` sends `raw: true`. A Claude result for the caller's organization then
  includes `raw`, with `{key, percent, resetsAt}` for each null or utilization-bearing usage key, followed by
  `{key, kind, model, percent}` for each `limits` entry. The human output prints one line per key.
- `notchling limits --tool <claude|codex|agy> [--pool <name>]` exits 0 when usable and 1 (`failed`) when not, the
  reply in the error's `result`; `--json` prints one value either way. A caller's mistake is a usage error, exit 2
  (`bad_request`), not an unusable tool: `unknown_tool` (the verdict's `tools` lists the known ones),
  `unknown_pool` (its `pools` lists them all) and `ambiguous_pool` (its `pools` lists the matches), and the message
  says what was wrong (`Unknown tool x. Pick one of: claude, codex.`, `agy has no pool x. Pick a pool with --pool: a, b.`).
- The other commands read ops that already existed and are now `AGENT_READ`: `settings.switches` (`switches`),
  `awake.state` (`awake`; `awake on|off` sets the free `mode` key through `settings set`), `versions.get`,
  `versions.latest` and `versions.workers` (`versions [--latest] [--workers]`), and `catalog.roles` (`roles`).
- `notchling sessions history [--limit <n>] [--before <cursor>] [--json]` sends `sessions.history` and prints the reply as JSON, as `notchling search` does. It is in the `notchling-sessions` skill.
- `notchling sessions message <session> <message> [--format markdown|html] [--json]` sends `sessions.message` and prints the reply as JSON, as `notchling sessions history` does. It is in the `notchling-sessions` skill. The phone has no Copy as HTML: this reads the Mac's transcript only.
- `notchling search <words> [--kind pages|sessions] [--since <30m|24h|7d|date|seconds>] [--tool claude|codex|agy] [--project <folder>] [--account <value>] [--owner <value>] [--section <name>] [--state <name>] [--when today|<n>d|YYYY-MM] [--mode text|hybrid|semantic] [--limit <n>]` sends `search.query`; the facet flags become `filter`. `notchling facets <sessions|pages> <name> [--prefix <text>] [--limit <n>]` reads `search.facets`, `notchling semantic` reads `embed.status`, and `notchling semantic download <model>` asks with `embed.request` and waits for the card (`--no-wait` to not). All are in the `notchling-pages` skill.

## `outbox_ops.rs`

The Outbox ([design](superpowers/specs/2026-11-15-outbox-design.md), [decision](decisions/XXXX-outbox.md)): a message to a session is saved in the daemon's `outbox` table first and a postman per session types or starts it as soon as the session can take it, in order. App tier, served by `OutboxOps`. Every op but `outbox.list` is refused with `forbidden` and [`ACTING_OFF`] while the `acting` switch is off (messages already saved wait); `outbox.list` only reads.

| Op | Args | Reply |
| --- | --- | --- |
| `session.send` | `{id, text, clear_box?: bool, options?: {model?, effort?}, delivery?: "queue" \| "steer", via?}` | `{"outboxId", "session", "state": "queued", "position": n}`; `position` is 1 for the head of the session's mailbox. Rows are never joined at save time: each send is its own row, and rows still `queued` right behind a head when it is taken go with it as one message (see below)` |
| `outbox.list` | `{session?}` | `[row...]` in order, every session or one; on a client node whose app follows the `outbox` topic, a list of every session (or of a qualified remote `session`, when it is not forwarded) also holds the remote rows the daemon already knows, after the local ones, each with `session` qualified `<node>/<session>` and in the owner's queue order |
| `outbox.edit` | `{id, text}` | `{"edited": true}` |
| `outbox.remove` | `{id, sent?: bool}` | `{"removed": true}`; `sent: true` is Mark as Sent and is only for an `unsure` row |
| `outbox.hold` | `{id, on: bool}` | `{"held": bool}`; `on: true` keeps a `queued` or `waiting` row from being typed for 10 minutes (Edit holds a row while it is open), `on: false` lets it go |
| `outbox.resend` | `{id, clear_box?: bool, resume?: bool}` | `{"state": "queued"}` |
| `outbox.discard` | `{session}` | `{"discarded": n}`: how many rows it removed |

`id` of `session.send` is a row id from `sessions.list` (a Claude Code job, `codex:<session>` or `agy:<session>`). `session` of `outbox.list` and `outbox.discard` is such a row id too (a bare session key is accepted); the rows carry the session's key (the job's short id, `codex:<id>`, `agy:<id>`), which survives `/clear`, a respawn and a move. `id` of the other ops is a row's own id (`outbox.list`'s `id`, the `outboxId` of a send). `options` (Codex `model` and `effort`) is read only when it is an object and is checked again at delivery with `codex.send`'s rules. `via` is `chat`, `notch`, `phone` or `agent`; left out it comes from the caller.

`session.send` refuses before anything is saved (all `bad_request` unless noted):

- `id is needed`, `text is needed` when an argument is missing or not a string.
- `Type a message first.` for empty text; `That message is over 100 KB.` for text over 100 KB.
- `No such session.` for an id the daemon doesn't know, and for a Codex or Antigravity session with no rollout or summary.
- `Reply in its terminal.` for a session that takes no replies (another terminal app, an `exec` command job).
- `That command opens a menu; open the session's terminal.` for a Claude Code slash command that opens a menu (`/plugin`, `/mcp`, ...).
- `Start the session with codex.send or agy.send.` for a draft id (`codex-new:`, `agy-new:`).
- `failed`: an Antigravity session another `agy` holds (what Chat says), `200 messages are already waiting for this session.`, `Couldn't save the message.`

`outbox.edit`, `.remove` and `.resend` refuse with:

- `bad_request` `No such message.` when the row is gone.
- `failed` `It's being sent.` on a row that `outbox.remove` finds `sending`, or that `outbox.edit` finds `sending` or `unsure` (an `unsure` message may already be in the session, so it can only be sent again or removed); `failed` `It's in the session's queue.` on an `in_queue` row (edit and remove). Discard removes an `in_queue` row, since it is an explicit act.
- `outbox.edit` also refuses empty text, text over 100 KB and a menu command (the `session.send` words). A successful edit puts the row back to `queued` (from `queued`, `waiting`, `box`, `stopped` or `gone`), keeps its place and clears its back-off and Clear Box choice.
- `outbox.resend` is Send Again on `unsure` (the person decided it may go again), Clear Box and Send on `box` (`clear_box: true`, else `bad_request` `The box has other text; clear it to send.`), Resume and Send on `stopped` (`resume: true`, else `bad_request` `Resume the session to send.`; `failed` `Resume isn't available.` without a resumer) and Try Now on a `waiting` row whose `why` is `retry`. Any other row is `bad_request` `There's nothing to send again.`; a row that changed meanwhile is `failed` `The message changed; try again.`

A Notchling Agent session (`notchling:<id>`) takes `session.send`, `session.reply` and `session.say` like any other session. The row's postman hands the message to the daemon-hosted runner (`outbox_runners.rs` `NotchlingCourier`); `No such session.` is for an id no host knows. `delivery` is `queue` (the default) or `steer`, anything else is `bad_request` `delivery is queue or steer`, and is kept in the row's `options`. An idle agent starts a turn with the message; a working one queues it for after the turn (`queue`) or takes it into the running turn (`steer`). The row is Sent once the agent's transcript has a `user` line with the row's id, in queue while there is only a `queued` line (`outbox.remove` then takes it back through the runner), and Unsure if the line was `dropped` or never came. A queued line that the agent already took is refused with `failed` `Already delivered.` The server dedupes by the row's id, so a restarted daemon never sends it twice. `session.say` records the verified caller session as `by` in the row's `options`; `session.unsay {id, outbox}` takes back only a message whose `by` is the caller and refuses another session's with `forbidden` `That isn't your message.`, a caller that is not a verified session with `bad_request`, and a line already taken with `Already delivered.`

One owner moves a hosted row at a time (`outbox_ops_hosted.rs`, `Claim`): the postman's gate, its send and its watch, `session.take_back`, `outbox.remove`, `session.unsay` and `outbox.edit` each claim the row first. The postman never waits for a claim: it comes back at its next tick. A take back waits for a gate, a watch or another take back to finish, and is refused at once with `failed` `It's being sent.` while the row is being sent (a claim by the sender, or state `sending`); `session.take_back` judges the newest row that is `queued`, `waiting`, `in_queue` or `sending` and never passes over it to take an older one. A row keeps its own record of a send attempt (`handed`, set when the postman takes it to `sending`; an edit, a retry or a put back does not clear it). A `queued` or `waiting` row that was never handed over is deleted here. A row that was handed over, or is `in_queue`, is first taken back from the host (`_notchling/take_back` answers `{taken, seen}`): taken, or never seen by the host, deletes the row; seen and no longer waiting is `failed` `Already delivered.` and the row stays. The delete is conditional: a row that changed under the host call is judged again, and after 8 rounds the answer is `failed` `It changed while you edited it.` `outbox.edit` of a handed row takes the old text back from the host first, is refused with `Already delivered.` when the host took it, and otherwise clears `handed` in the same statement as the edit. A handed row is never joined behind a head. A host from before the `seen` answer is judged by the transcript (no line or a dropped line: not held). A take back that waits 15 s for another owner is refused with `failed` `It's busy. Try again.` `outbox.remove` of a `box`, `stopped` or `gone` row asks the host the same way but deletes the row even when it was delivered; `session.unsay` refuses it. An `unsure` row is removed here as before.

`outbox.discard` removes every row of the session except one that is `sending`, `in_queue` ones included.

Joining at the take. When the head of a session is taken to be typed, the rows right behind it that are still `queued` (or `waiting` for the queue, the turn or a dialog), never tried and not held by `outbox.hold`, go with it as one message, a blank line between them, and are deleted (`outbox.removed` with `why` `joined` and `into` the head's id; `session.outbox` `then` is `joined`). It stops at the first row that is a command, a shell line (`!...`, judged after hidden characters are removed, as the text is typed), `clear_box`, of another kind or with other options, one that was put back by Retry or that a `session.reply` call is waiting on, and at 100 KB. A head that a `session.reply` call is waiting on takes nothing. The head keeps its id and its row says how many messages it carries (`joined`).

An unsure head holds its session's mailbox for at most two minutes (`asideAtMs` says when). Then it steps aside (`asideMs`, `session.outbox` `then` `aside`): the rows behind it go on, nothing is typed again by itself, its buttons stay (Retry is `outbox.resend`, Mark as Sent is `outbox.remove {sent: true}`) and the daemon still looks for it in the transcript for 10 minutes. An `unsure` head with rows queued behind it steps aside before the two minutes once its session has stayed idle at its prompt for 3 seconds (job status `idle`, no dialog, nothing in Claude Code's queue, not in safe mode) and it has been unsure for 3 seconds, and only while a row behind it can go (not held, not backing off); it is looked at again every second until then, and a row that turns out to have landed is settled as Sent first. A second `unsure` row in a row in the same session holds the mailbox with no timer, and no early step-aside applies to it; a message that is Sent or found in between ends the run, and a restart, a Remove or a Discard does not. Retry on a row that stepped aside puts it back in line by its place, but it waits while a later row is being sent, is in Claude Code's queue or holds as `unsure`.

A row on the wire: `{id, session, tool, kind, text, state, position, queuedMs, updatedMs, via, why?, attemptMs?, asideAtMs?, asideMs?, heldUntilMs?, joined?, box?, error?}`.

- `tool` is `claude`, `codex` or `antigravity`; `kind` is `prompt` or `command` (a Claude Code message that starts with `/`); `via` is as above; `position` counts from 1 within its session.
- `state` is `queued`, `waiting`, `sending`, `in_queue` (in Claude Code's own queue; the model has not read it yet), `unsure` (may already be in; the person decides), `box` (the session's input box holds other text), `stopped` or `gone`.
- `why` is a code for `waiting` (`dialog`, `queue`, `turn`, `retry`, `wake`, `checking`, `unreadable`, `login_needed`, `answer`: a command such as `/model` was typed and the session opened a dialog because of it; the message is delivered and waits for the person's choice, never typed again, and goes when the screen shows no dialog on a few reads in a row, or on one read once the session went from waiting to idle), `unsure` (`not_found`, `restart`, `dropped`, `answer`: no answer was seen within 10 minutes), `box` (`not_cleared`, `mixed`); there is none for `in_queue`. `checking` ("Checking the session…"), `unreadable` ("Can't read the session's status") and `login_needed` ("Sign in needed": the session's Claude login expired, the message is held and goes on its own once the transcript shows a later real turn or `Login successful`; a slash command or an answer is never held for it) are only in the wire, never in `notchling.db`, where such a row has no `why`, so an older daemon reads the database; an older app that does not know `login_needed` reads the row with no `why` and shows it as queued.
- `asideAtMs` (an `unsure` head that holds the mailbox) is when it steps aside; `asideMs` (an `unsure` row that has) is when it did; `heldUntilMs` is the end of an `outbox.hold` lease; `joined` is how many messages a row carries when more than one.
- `attemptMs` (an `unsure` row only) is when its last attempt began; Chat hides the row's bubble once the transcript holds the message dated at or after it. The daemon looks at an `unsure` row's transcript again every 5 s for 10 minutes and, when the message turns up, settles the row as sent (never sends it again).
- `box` (a `box` row only) is the text the input box holds and `error` (a Codex or Antigravity `retry` row only) is what went wrong. Both live in the daemon's memory, so a restart drops them, and neither is ever written to a log, an event or the audit.
- `wake` (`waiting`) is a `retry` row whose last try read "Couldn't wake" from `claude attach`: the session is finished and cannot start again, for one because its conversation is open in another terminal or in Claude Desktop. `error` is Claude Code's own reason. It is only shown on the wire; what is stored (receipts) stays `retry`, and the message is tried again on the usual backoff. An older app that does not know `wake` reads the row with no `why` and shows it as queued.

Sent, removed, discarded and dropped rows are deleted, not listed. A row never expires by age; one that has waited 7 days is raised once in the Inbox (kind `outbox_unsent`, Send and Discard).

Topic `outbox` (app tier, so an agent never reads message text): `outbox.changed {row}` after every insert or change, and `outbox.removed {id, session, why}` with `why` `sent`, `removed`, `discarded`, `joined` (with `into`) or `session_removed`. A client reads the list once and follows the topic. Events, audit and Activity carry `session.outbox` with the row's change, its length and `via`, never its text.

Cluster. A session belongs to the node that runs it and its mailbox stays there. `session.send` with a qualified id (`<node>/<job>`), and `outbox.edit`, `.remove`, `.resend`, `.discard` and `.list` with a qualified `session` argument, are forwarded to that node, which runs them on its own Outbox (`policy.rs`: `session.send` by `id`, the others by `session`). The row id of `outbox.edit`, `.remove` and `.resend` names no node, so the app adds the row's qualified `session` beside it and the daemon ignores it on the node that owns the row. Only the app, from a client or home node, may forward; a Worker may not. A node tells its peers `outbox.changed` (with no data) and `outbox.removed {id, session, why}` and never message text; a client node whose app follows the topic asks the owner for its list and publishes the rows with `session` qualified as `<node>/<session>`, and only the difference from the last list, in the owner's queue order. That list is also what `outbox.list` adds to its answer (so an app that reconnects, or a second app, is seeded without waiting for a row to change). A list answer that was started before a peer event arrived is dropped and asked again at once, so a `sent` removal is never undone by an older list; a failed ask is tried again after 5 s, not 30.

## `pages_ops.rs`

E7 in the daemon: the pages library and the session index as agent-tier read ops (Milestone 5).
Reads always work, whatever the `acting` switch says; nothing here acts or writes the library
(`notchling hook` does, in its own process: `hook_pages.rs`).

| Op | Args | Reply |
| --- | --- | --- |
| `search.query` | `{text?: string, limit?: int, kind?: string, since?: number\|string, corpora?: [string], filter?: Filter, mode?: "text"|"hybrid"|"semantic"}` | `{"pages": [Page], "sessions": [Session], "indexing": bool, "indexedSince": number|null, "refreshing": bool, "disabled": [string], "dropped": [string], "truncated"?: true, "semantic"?: {"state": string, "coverage": {"chunks": int, "vectors": int}}, "settings"?: [{"id": string, "score": number}]}` (with `mode` other than `text` a row has `match`: `text`, `semantic` or `both`; a page found by its body also has `snippet` and `highlights`; an agent reply also has `organization`, `masked`, `window_days`) |
| `embed.status` | `{}` | `{"state": string, "fetch": [{"model": string, "state": "downloading"|"ready"|"failed"|"cancelled"|"absent", "bytes": int, "total": int, "error"?: string}], "models": [{"id": string, "present": bool, "verified": bool}], "corpora": [{"corpus": string, "docs": int, "chunks": int, "embedded": {model: int}}], "paused": bool, "budget": {"cpu_ms": int, "wall_ms": int, "paused": "no"|"user"|"low_power"|"thermal"}, "error": string|null, "backlog": int, "stored": int, "organization"?: string}` (`organization` only to an agent, which gets no `corpora`, `backlog` or `stored`; `verified` is always `false` for now and reserved) |
| `embed.settings` | `{docs: [{id: string, text: string}]}` | `{"stored": int}` (app tier; the app hands over its settings text to embed, at most 200 docs of 4000 characters; replaces the last set and wakes the embed worker) |
| `embed.remove` | `{model: string}` | `{"removed": bool}` (app tier; cancels that model's download, drops its vectors, unloads it and deletes its folder `models/<folder>` when the manifest lists it) |
| `embed.fetch` | `{model: string}` | `{"state": "downloading"}` (app tier, never an agent on its own: a download is the user's to agree to, so an agent asks with `embed.request` and the app calls this with the card's `consentId` on a yes. Answers at once; `forbidden` with `reason: "semantic_off"` and "Turn on Semantic Search first." while the switch is off; a model the manifest does not list is `bad_request`. A second call for the same model starts nothing and answers the same. One thread per model downloads the manifest's files over https to `models/<folder>/*.part`, checks size and SHA-256, renames, and for `static-mrl` converts the table with `notchling-embed convert-static` and deletes `table-f32.safetensors`; at most one `embed.changed` a second) |
| `embed.fetch.cancel` | `{model: string}` | `{"cancelled": bool}` (app tier; stops that download and keeps the `.part` file for a later resume; false when nothing was running) |
| `embed.refresh` | `{}` | `{}` (app tier; re-reads the search settings and starts an embed pass now) |
| `pages.list` | `{}` | `{"pages": [Page], "truncated": bool}` |
| `search.facets` | `{corpus: string, name: string, prefix?: string, limit?: int}` | `{"values": [{"value": string, "label": string, "count": int}], "disabled": [string], "dropped": [string]}` |
| `pages.find` | `{query: string}` | `{"pages": [Page + {"describe": string}], "truncated": bool}` |

| Event | Topic | Body | When |
| --- | --- | --- | --- |
| `embed.changed` | `embed` (app tier) | `{state, coverage, fetch}`: `state` as in `embed.status`, `coverage` its `corpora`, `fetch` one model's download row or `null` | at once when the state, the pause or the corpora change, else at most once a second; for a download, every progress line (at most one a second per model), its end, and `absent` after `embed.remove` |

`Page` (the fields of `pages.json`, plus two):

```json
{"id": "AbCdEfGhIjKlMnOpQrStUv", "title": "Cost Report", "url": "https://claude.ai/artifact/AbCd...",
 "project": "notchling", "account": "me@example.com", "updated": 1794150245.0,
 "version": "1793506664-65e3", "folder": "cost-report-1a2b3c4d", "file": "index.html",
 "source": "/w/report.html", "path": "/.../pages/cost-report-1a2b3c4d/index.html"}
```

- `id` is the last part of the claude.ai link, `null` for a page that never got a link.
- `url`, `source`, `project`, `account` and `version` are `""` when unknown.
- `updated` is seconds since 1970. Pages come newest first.
- `path` is the page's local copy, absolute; `null` when the stored folder or file name is not
  a plain name. It is what the pages window loads. `index.html` beside the folders is the
  library's own list page.

`Session`:

```json
{"key": "claude:ab12", "tool": "claude" | "codex" | "agy", "session_id": "ab12",
 "title": "Token cache work", "folder": "/w/app", "path": "/.../ab12.jsonl",
 "config_dir": "/Users/me/.claude-lanes/work" | null, "parent": null | "codex:0199a1b2",
 "modified": 1794150245.0,
 "snippet": "...the stale token cache..." | null, "highlights": [[4, 9]], "score": 61.5}
```

- `key` is Chat's row id (`claude:<id>`, `codex:<id>`, `agy:<id>`); Return on a session opens it
  with that.
- `parent` is `null` for a session. A Codex subagent's rollout is a hit of its own (its own task
  and words, none of the parent's history it was forked from) with `parent` set to the row id
  of the session that spawned it; it is not a Chat row, so a client opens `parent` instead. A
  subagent whose rollout does not name its parent is not indexed.
- `path` is `""` for Antigravity (found by title). `config_dir` is the lane's folder, `null` for
  `~/.claude`.
- `snippet` is a cut of the text around the match, `null` when only the title or folder
  matched or there was no query; `highlights` are byte ranges `[start, end)` into the snippet.

`Filter` (`search.query`): an object of optional lists `tool`, `project`, `account`, `section`, `owner`, `kind`, `state` (strings) and optional numbers `after` (inclusive) and `before` (exclusive), epoch seconds. A value matches any of its list, every name must match; a corpus without that facet matches nothing. Sessions carry `tool`, `project` (the folder) and `account` (the one active when the session started, `unknown` if none); pages carry `owner` and `project`; time is a session's `modified` and a page's `updated`. A hit has `facets`, an object of its values (an agent sees `account` and `owner` masked, and may filter by the masked value). A malformed filter is a bad request that names the field. An empty `text` with a filter lists the latest sessions that match.

`search.query`:
- `text` is split on whitespace; a page needs every word in its title, project, account or
  link (a pasted link or id finds its page); a session needs every word in its title, folder
  or text. `text` empty or missing lists the newest of each.
- Pages: words in the title first, newest first within each, then pages found only by the words in
  their body, best match first, each with a `snippet`; at most 20 (6 for an empty
  `text`), and no more than `limit`. Sessions: at most `limit` (default 30, 6 for an empty
  `text`; capped at 200). For an agent the organization cut runs on a pool of 1000
  candidates before `limit` applies, so another organization's hits never push its own out.
- The reply is the index as it is: a refresh runs in the background when the last one is 8 s
  old or more, and `indexing` says one is running, so a client asks again a moment later. The
  very first query waits up to 2 s for the first refresh.
- `corpora` (default `["pages", "sessions"]`) names what to search by category id (`sessions`, `settings`,
  `pages`, `inbox`, `actions`, `activity`, `vault`, `machines`). `disabled` lists the asked ids whose
  category is off in the `searchCategories` setting (for every caller, agents too); `dropped` lists the
  asked ids the daemon does not answer (the app answers `settings`, `inbox`, `actions`; `activity`, `vault`
  and `machines` are not built yet) and unknown ids. With Sessions off the daemon empties the sessions
  corpus of `search.db` and does not refresh it; with Pages off it empties the pages corpus.
- The daemon reads `searchIndexRange` (`14d`, `30d` or `all`, default `all`) on each query and when the
  setting is written, so a change needs no restart: a shorter range drops older sessions in the next
  pass, a longer one reads only the files it does not hold. `embed.refresh {}` (app tier, answers `{}`) re-reads
  both keys and starts a pass now. Session text is read back from `search.db` for the rows returned, never
  held in memory.
- The daemon indexes every transcript on disk by default (`searchIndexRange` is `all`), newest first and saved
  as it goes, so the first full pass can take a while and `indexedSince` (epoch seconds of the oldest
  session indexed so far, `null` once everything is indexed) tells a client how far back it reaches;
  `refreshing` is `indexing` under the plan's name. Later passes only stat the files. An agent still sees
  the last 14 days. Page bodies are indexed in the `pages` corpus of `search.db`, stamped by `updated` and
  `version`; a removed page leaves the index.

`pages.find`: the page with this link or id, else the pages holding every word (an empty query
is every page). `describe` is the text `notchling page` prints.

A reply is one line and a line is at most 1 MiB, so `pages.list` and `pages.find` stop at 1000
pages or 700 KB and say `"truncated": true`.

## `providers_ops.rs`

Milestone 6's provider ops (E8b): the accounts of Codex, Antigravity and Claude Desktop over
[`notchling_engine::providers`]. App tier (recorded by the server like every app-tier op) and
behind the `accounts` switch, which is off at every start.

While the switch is off every op answers `forbidden` with [`ACCOUNTS_OFF`], and nothing runs: no
Keychain, no process, no network, no file write, no read of a login. The one exception is
`providers.list`, which lists the saved account names from the daemon's own files (the plan:
"listing saved account names from the daemon's own files still works"); it says `accounts_on:
false`, names no active account, and does not even ask whether an app is installed.

| Op | Args | Reply |
| --- | --- | --- |
| `providers.list` | `{sync?: bool}` (default true) | `{"accounts_on", "providers": [{id, title, capabilities, available, state: {accounts: [{id, email, plan, needs_login, switchable}], active_id, busy, adding, add_attempt?, sign_in_url, unlisted_active_title}}], "syncing"?: true}` |
| `providers.usage` | `{provider, refresh?: bool}` | `{"provider", "reports": {<account id>: {fetched, groups: [{name, bars: [{label, kind, percent, resets_at, projected?: true}]}]}}, "standing"?: {<account id>: {reached: "credits" \| "limit" \| null, credits: {unlimited, balance} \| null}}, "refreshing"?: true}` |
| `providers.switch` | `{provider, id, confirm?: bool}` | `{"state": "switched", provider, id}`, `{"state": "needs_confirmation", confirmation: {title, message, button}}` (pass `confirm: true` after asking), or `{"state": "switching"}` when it takes over 4.5 s; code `failed` with the reason otherwise |
| `providers.refresh` | `{provider, id}` (app tier; `accounts` switch) | `{"state": "refreshed", provider, id, source, fetched, trace}`, or `{"state": "refreshing", provider, id}` when it takes over the reply's wait. Reads the limits of an account that is not in use by running the tool as that account in a private folder (Antigravity only: `agy usage --json`). Code `failed` with `reason` one of `no_agy`, `agy_too_old`, `sign_in`, `not_eligible`, `api_key`, `network`, `timeout`, `turn_started`, `wrong_account`, `live_changed`, `in_use`, `busy`, `cooldown`, `bad_output`, `active`, `no_account`, `cancelled`, `failed`, `agy_not_isolated`, `no_live_login`, `unsupported_os` (Windows, where Refresh is not built) and fixed words; `trace` has no token and says `isolation` (`verified`, `probed`, `failed` or `no_live_login`). Before the first read with a given agy path and version, Notchling runs that agy once in a private folder with no login; only if a login was in use before and after, unchanged, and the probe ended signed out (the browser stub was called, or the output says no login is there; an expired or rejected login is not proof), with no chat, is that path and version recorded as verified (`agy-isolation.json` in the data folder). Without a login in use there is nothing to check against, so no probe runs and nothing is recorded: the read is refused with `no_live_login` and can be retried after signing in. Any other probe result is refused with `agy_not_isolated`, turns Refresh off until Notchling restarts and records that path and version as failed in the same file, so it is never probed again. In the Print form (agy before 1.5.22), any output that is not JSON after exit 0 counts as a started chat and turns Refresh off until Notchling restarts, even when the run was also stopped or its result discarded. The whole read, its version check and that probe share 90 seconds. A change of the login in use during the read (its account or refresh token, not a renewed access token) refuses that read as `live_changed` without turning Refresh off. `id` in the reply and the event is masked for an `email:` id. A slow read ends as a `providers.changed` event with `reason: "usage"`, `refresh: "done" \| "failed"`, `id`, `error?` and `trace` |
| `providers.add.begin` | `{provider, confirm?: bool}` | `{"state": "waiting", provider, attempt, sign_in_url?}`, `needs_confirmation` as above, or `{"state": "starting", attempt}` |
| `providers.add.cancel` | `{provider, attempt?}` | `{"cancelled": true}` once the add has ended, or `{"state": "cancelling"}` while it is still ending; with `attempt`, only that add is cancelled, and a cancel for an add that is no longer running changes nothing |
| `providers.remove` | `{provider, id}` | `{"removed": true}`: forgets the saved login; the account stays signed in if it is the one in use |

`percent` in a bar is always the share used, whatever the tool's own page shows (ChatGPT's usage page shows what is left; the app turns it over for Codex). `standing` is only for an account whose last read said it is blocked (`reached`: `credits` when the workspace has no credits, `limit` for any other refusal) or has credits to show (`unlimited`, or a plain positive `balance` string); an account with neither is absent, and so is the whole key when none has one. Only Codex fills it today.

`provider` is `codex`, `antigravity` or `claudeDesktop`. Events on topic `providers` (app tier):
`providers.changed {provider, reason: "sync" | "usage" | "switch" | "add" | "remove", state?,
id?, error?, sign_in_url?, attempt?}`. An add flow's progress (`started`, `waiting` with the sign-in page
once Codex prints it, then `done`, `cancelled` or `failed`) arrives as `reason: "add"` events; a
switch or refresh that outlasts its reply ends as one too. No token, cookie or login is in a
reply or an event; a failure's text is fixed words.

`attempt` names one add: a number that starts at 1 when the daemon starts and goes up by one for
every `providers.add.begin` that takes the provider's turn, whoever called it. The reply carries it and
so does every `reason: "add"` event of that add, so a follower matches an add's ending by
`attempt`, never by the provider alone. It says nothing about the account. `providers.list` names
it as `add_attempt` in the provider's state from the moment `providers.add.begin` takes the turn
until that add has ended, through a begin that answers `starting` and a cancel that answers
`cancelling`, so a client keeps an attempt while the list still names it (even with `adding` false)
and drops it once a list read that began after the begin's reply doesn't. The state is one read:
`adding` is never true without the `add_attempt` of the add it belongs to, and `busy` is true
whenever an add or a switch holds the provider's turn (a begin still `starting` included), which is
when another `providers.add.begin` or `providers.switch` would be refused. A client offers no add,
switch or remove while `busy`, `adding` or `add_attempt` is set, and a begin that fails leaves the
attempt it holds alone. While the switch is off the list names no `add_attempt`. The daemon also keeps,
in memory only and for the last 16 adds that ended `done`, which accounts each stored. Codex and
Antigravity name the one account their sign-in ended on, and the record holds it unless it was
listed or in use once the add had started, before its first poll (Claude Desktop names an account
only if it held no saved copy of it and it was not the one in use, cookies and all, when the add began); a login another sign-in made
meanwhile (a `codex login` in a terminal) is never in it. A provider that names no account is
recorded by what is listed at `done` and was not known then. Before an add starts, the provider
is read once, so a login in use that Notchling had not listed yet counts as known. The record is
made before the `done` event goes out, while the add still holds the provider's turn, so no
other add's account is ever in it.

One switch or add flow per provider at a time. A flow that waits for the user stops being
polled the moment the switch turns off and is abandoned (`AccountProvider::abandon_add`: Codex's
`codex login` stopped and its scratch home removed; nothing written or restored, the event's
`note` says where a provider was left), and is cancelled when the daemon stops while it is on.

## `settings_ops.rs`

Agents read and change Notchling's settings ([decision 0020](decisions/0020-agents-change-settings-by-class.md)). Every key in `crates/engine/src/settings/keys.rs` carries a class for agents: `free` (an agent sets it at once), `ask` (the user allows or denies the change in the Inbox) or `never` (only the user, in Notchling). The five switches are listed as `switch.acting`, `switch.bridge`, `switch.accounts`, `switch.vault` and `switch.install` (a bare `acting`, `bridge`, `vault` or `install` finds them too; `accounts` is the saved-logins key), always `never`: `settings.set_acting`, `bridge.set` and `settings.set_switch` stay app tier.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `settings.list` | agent | `{}` | `{settings: [Entry]}`: the five switches first, then every key in `keys.rs` order |
| `settings.get` | agent | `{key}` | `Entry`, plus `pending: [{id, value}]` while asks for the key wait |
| `settings.set` | agent | `{key, value, wait?: seconds}` | `{key, value, state: "applied", changed}` for a `free` key, or any `free` or `ask` key from the app tier; `Ask` for an `ask` key from the agent tier |
| `settings.asked` | agent | `{id, wait?: seconds, waitMs?}` | `Ask` |

`Entry` is `{key, title, description, kind, class, why, allowed?, range?: [low, high], value?, default?, switch?: true}`, `kind` one of `bool`, `int`, `number`, `string`, `list`, `object`, `json`, and `class` one of `free`, `ask`, `never`. An agent-tier caller gets `value` and `default` only for `free` and `ask` keys and the switches (a switch's `value` is its state in this run, `null` when unknown); the app tier gets every value.

The Notchling Agent defaults `agentDefaultEndpoint` (text, no default, empty means none; `ask`), `agentDefaultMode` (`plan`, `ask` or `edits`, default `ask`, never `full`; `ask`) and `agentIdleMinutes` (int, 1 to 120, default 10; `free`) fill what a start leaves out: `notchling agent` without `--endpoint` or `--mode`, and `session.start` and `session.new` with `tool` `agent` without `endpoint` or `mode`. What the caller names always wins, and a default is never `full`. A default endpoint that is no longer saved is `bad_request` reason `bad_value`, field `endpoint`, and says to choose another in Settings > Notchling Agent (the CLI exits 2 with the same words). `notchling session new --tool agent` needs only `--model`.

The delegation switches `delegateCodex`, `delegateAgy` and `delegateClaude` (bool, on by default) are `ask` keys with one exception: an agent's `settings.set` to `false` applies at once with no card (`frees_when_off` in `keys.rs`), since turning a tool off only narrows what agents may do; turning one on asks the user as any `ask` key. `notchling delegate <tool>` reads the switch from the settings store itself, with no daemon call, and refuses a tool that is off with exit 4 (`refused`), `error.reason` `switch_off`, and `error.ask` `{command: "notchling settings set <key> true", kind: "settings", key, text}`. `notchling delegate-models` and `--for <role>` never list or pick a tool that is off and print a `note:` line (`--json`: `"off": true` under the tool, and the note in `notes` for `--for`). An off switch never stops a job that is already running. The account lists `delegateClaudeAccounts`, `delegateCodexAccounts` and `delegateAgyAccounts` (string lists of account ids) are `never` keys: an agent reads the delegation pool, never sets a list; `settings.set` from an agent is `forbidden`, and the user turns accounts on in Settings, Delegation.

`value` is JSON of the key's type, or text: `"true"`, `"off"`, `"90"` and `"8MB"` become `true`, `false`, `90` and `"8mb"` (`KeySpec::read_value`). It is then checked against the key's type, `allowed` list and range (`KeySpec::check`); a bad one is `bad_request` saying what the key takes ("chatHistory takes one of 2mb, 4mb, 8mb, 16mb."). An unknown key is `bad_request`, naming up to three agent-settable keys whose name or title holds the word. A switch or a `never` key is `forbidden`, for the app tier too: the app writes its own records itself.

`Ask` is `{id, key, value, state, message}`, `state` one of `waiting`, `applying`, `applied`, `denied`, `expired`, `withdrawn` (the daemon stopped first) or `failed`. An ask raises an inbox item (`setting:<id>`, kind `setting_change`, actions `allow` and `deny`, expiring with the ask after [`ASK_WAIT`], 300 s) that the Mac or a paired phone answers; the first answer wins. Allow writes the value; Deny, no answer or a stop leave it as it was. The item's responder only marks the ask (it runs under the inbox lock); the ask thread in `settings_asks.rs` writes the value, closes expired asks and their items, and withdraws the asks still waiting at `close`. `wait` (0 to 60 s, default 0) holds the call until the ask ends, and `waitMs` (0 to 60000) in its place holds it in milliseconds, so the command line can wait out the last part of a second; `settings.asked` polls it, and an ended ask is kept 10 minutes. An allowed ask is written even when nothing polls it any more. With no app following `inbox` an ask is refused at once with `needs_approval`; at most 8 wait at a time (`failed` beyond that).

A write goes to `notchling.db` (the limit keys `limitMode`, `codexLimitMode`, `antigravityLimitMode` and `limitSwitchAt` first to the daemon's `LimitConfig`, as `limits.set_mode` does), then out on `settings` as `settings.changed {key, value, by: "agent" | "app", ask?: id}`, set or not. The app reads the key back from the store on that event, so an older event never undoes a newer write. The Settings sheet writes the store itself and applies its own change in place; it doesn't go through this op, so it isn't on the topic. Every `settings.set` from the agent tier is a `settings.agent` event (committed to the Audit before the write) with result `set`, `asked`, `allowed`, `denied`, `expired`, `withdrawn`, `failed`, `refused`, `bad_value`, `unknown_key`, `no_app` or `full`, and the key (a hash for an unknown key), the value's length and its hash, never the value. Reads are not recorded.

## `shells_ops.rs`

A session's own background shells (`shells.mine`, `shells.stuck`, `shells.stop`; the Details Panel's rows and Stop use the same engine code, `engine/src/transcript/shells.rs`, `shells_stuck.rs`, `shells_stop.rs`). The session is the caller's verified one (`bound_identity`); a caller the daemon can't tie to a session gets `forbidden` with reason `no_session`, and no op takes another session's shells.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `shells.mine` | agent | `{}` | `{shells: [shell, ...]}`, newest first |
| `shells.stuck` | agent | `{}` | `{shells: [shell, ...]}`: only the shells of `shells.mine` whose `stuck` is true |
| `shells.stop` | agent, acts | `{id}` | `{id, stopped, state: "ended", killed}`; `stopped` is false when nothing was writing the shell's file any more. When processes still write the file after the stop and its grace, `{id, stopped: false, state: "running", killed, left: [pid], reason: "some_left"}` |

A shell is `{id, command, title, description, state: "running" or "ended", status, runningSecs, stuck, stuckReason, quietMin, output}`. `description` is the `description` of the Bash call that started it (what the shell is for), or `""` when the call had none; `title` is the description, else `Ran <command start>`. `status` is `running` or the way it ended (`completed`, `stopped`, `ended`, ...). `runningSecs` comes from the launch time in the transcript and is null for an ended shell. `stuck` is true for a running shell whose `pgrep -f` pattern also matches its own command line (`stuckReason: "matches_itself"`, at any age) or whose command is a `while`/`until` loop over `pgrep` and `sleep` that has run over 30 minutes (`"long_wait_loop"`).

No progress (`stuckReason: "no_progress"`, `quietMin` the minutes it has been quiet, null otherwise): a shell running more than 20 minutes whose process tree (every descendant of its writers) used at most 300 ms of CPU per minute over the last 10 minutes and whose output file did not change in size. The daemon samples every 60 s (`shells_watch.rs`: one `ps` per tick, and none while no session has a running shell; the samples live in `shells_progress::Tracker`, shared with this op) and the verdict needs samples at most 90 s apart across the window, so after a restart or a missed tick it starts over. When it holds it replaces `matches_itself` and `long_wait_loop` as the reason, because it was seen and they were guessed. A Keep Waiting answer in the Inbox hides the item for 30 minutes but not this field. The same verdict raises an Inbox item (kind `shell_stuck`, actions `stop` and `keep_waiting`).

`shells.stop` ends only processes that are that shell's. The output path is never taken from the arguments: it comes from the session's transcript and must be a regular file (not a symlink) at `<tmp>/claude-<uid>/<project>/<session>/tasks/<id>.output`, for this session and this id, or the op is refused (`forbidden`, reason `not_a_shell_output`). The processes holding that file open for writing (one `lsof`) are signalled only if they descend from the Claude Code process that owns the session (the caller's verified one); with no owner known the op is refused (`forbidden`, reason `owner_unknown`), and a writer that does not descend from it is left alone. A process group is signalled only when its leader is one of those writers and every member descends from the owner; otherwise each pid is signalled alone. Never a process group or pid of 0 or 1, the daemon, the app or the owner, and never a process named `claude`, `node`, `Notchling`, `notchling`, `notchlingd`, `codex` or `agy`. SIGTERM first; after 3 s SIGKILL only for a pid whose start time is still the one recorded, so a reused pid is not hit. The Details Panel's Stop (never an agent's `shells.stop`) may also end an orphan, only when the session's owner is unknown or gone; while the owner lives only its descendants are ended. It signals only processes that have the file open for writing, pid by pid and never by group. Writers are grouped by process group, and a group's writers are ended only if every live member is a writer or below one, has pid 1 or a member as its parent, is not protected, not an app bundle (`.app/Contents/`), not a terminal or multiplexer (Terminal, iTerm2, ghostty, alacritty, kitty, wezterm, tmux, screen), not an ancestor of the daemon, the app or a protected process, and has no live child outside the group that isn't a writer. After the stop and its grace the file's writers are read again; any left make the stop `some_left`, and the row stays Running. The owner pid comes from the daemon's identity for `shells.stop`; the app reads the session's file in `~/.claude/sessions` and accepts it only for a live `claude` or `node` process whose recorded `procStart` (a start-time text, or a number in seconds, milliseconds or Linux ticks) matches the process. `lsof` names are matched against the path and its real form (`/tmp` and `/var` are links into `/private` on macOS), and `ps` runs with `LC_ALL=C`. It is recorded in `agent.called`; `shells.mine` is not. `shells.mine` asks `lsof` once for all of the session's unfinished shells.

Errors: `forbidden` reason `no_session` for an unverified caller, `not_a_shell_output` or `owner_unknown` as above; `bad_request` with reason `other_session` for an id this session doesn't have (so another session's shell can't be named); `bad_request` when `id` is missing; `failed` when a process survives SIGKILL.

The `notchling` commands (`shells_cli.rs`). Exit codes as the table in the design: 0, 1, 2, 3, 4.

| Command | Op | Notes |
| --- | --- | --- |
| `notchling shells [--stuck] [--json]` | `shells.mine`, or `shells.stuck` with `--stuck` | One line per shell: `id  status  running-time  stuck  command`. |
| `notchling shells stop <id> [--json]` | `shells.stop` | Prints `Stopped <id>.` or `<id> had already ended.`; exits 1 with reason `some_left` when writers are left, and `--json` prints the error with the reply as `result` |

## `switch_asks.rs`

Switch requests ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 3). An agent asks for one of the eight switches to be turned on; the request is a `switch` consent request, answered on the Mac only (a phone may Deny, never Allow) and applied by the Mac's app. No tier turns a switch on through a request by itself: the daemon only opens and checks the request. When the user presses Allow, the app calls its own op with the request's id, `settings.set_acting {on: true, consentId}`, `bridge.set {on: true, consentId}` or `settings.set_switch {switch, on: true, consentId}`, and the daemon checks the id is waiting, for that same switch, unused and sent by the app that said hello, then uses it and runs the op in one step. The `switch.changed` event says cause `agent_request`. A yes lasts for this run: every switch is still off at every start, and a restart withdraws a yes that was `applying`. If the switch was turned on in the meantime, the yes is withdrawn, not applied.

On a cluster Worker (`switch_worker.rs`) with no app attached, the request never shows a card there and never turns a switch on by itself. For `acting`, the bridge or `install`, while the Worker reaches the home, the request opens on the Worker and its Inbox item reaches the home through the mirror; the home's Allow (from the Mac, never a phone) is forwarded to the Worker and moves the row to `applying`, and the home's app sets the switch with `cluster.member.set {node, desired, consentId}`. The mirror drops an item's `open`, so a switch request's item carries the switch's name in its own optional field `switch` (kept by the mirror only for `acting`, `bridge` and `install`); the app takes the node and the request's id from the qualified item id (`<node>/consent:<id>:<ms>`), reads the member's `desired` from `cluster.status`, turns that one switch on in it, and calls `cluster.member.set` only after `inbox.answer` reports the item answered. Deny never calls it. The Worker applies `desired` as it always does and marks the row `applied` once the switch is on, or `withdrawn` 5 minutes after the yes. With the home unreachable, or for `accounts`, `vault` and `cluster`, which the cluster never sets, the request is refused at open with `forbidden` reason `no_app`, "Open Notchling on «node» to allow this." A Worker with an app attached asks on its own app as a Mac does. `switch.off` acts on the Worker itself.

Turning a switch off needs no yes. `switch.off` turns it off, records `switch.changed` with cause `agent_request`, and raises an Inbox notice ("Claude Code turned off the cluster") with Turn On, which the Mac's app may press; a phone's Turn On is not taken.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `switch.request` | agent, acts | `{switch: "acting" \| "bridge" \| "accounts" \| "vault" \| "install" \| "cluster", on: true, dryRun?, consent?: {reason?, expiresInMs?, key?}}` | `{state: "waiting", request}`; a dry run replies `{dryRun: true, op, would: "ask", change, request, error: null}` |
| `switch.off` | agent, acts | `{switch}` | `{switch, on: false, changed}`; `changed` is false when it was already off |

Errors:

- `bad_request` with the usage text for an unknown switch or `on` other than `true`; `bad_request` reason `already_on`, "It is already on.", for a switch that is on, on the request and on the app's use of it.
- `forbidden` reason `no_app` on a Worker with no app attached, as above.
- `forbidden` reason `app_only` when anything but the Notchling app sends `consentId`, an agent included, even with a valid id; `needs_consent` when the id is used, closed, or for another switch.
- The rest as `consent_ops.rs` lists for the op that opens a request (limits, `key_reused`, `bad_value`).

The `notchling` commands (`switch_cli.rs`): `notchling switch on <name>` with the common flags (`--reason`, `--wait` or `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run`, `--json`) opens a request and waits for it, exiting by the request's state as `notchling consent` does; `notchling switch off <name> [--json]` exits 0 once the switch is off.

## `session_asks.rs`

Session requests ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 4). An agent starts a session and drives it with nine ops; each is checked by the daemon, and what the user must allow becomes a `session` or `session_stop` consent request. The ops that act (`session.new`, `session.reply`, `session.stop`, `session.interrupt`, `session.remove`, `codex.*`, `agy.*`) stay app-tier: no agent calls them. When the user presses Allow, the daemon runs the app-tier op itself (`session_live.rs`) with the request's stored change, and the request moves to `applied`. Everything needs Act on Sessions (`acting`) on; with it off every op answers `forbidden` reason `switch_off` and `ask: {command: "notchling switch on acting", kind: "switch"}`, and a yes given before it went off is withdrawn, not applied.

Who may do what, by the caller's relation to the target. Own is the caller's session; Child is a session this one started (recorded in `session-children.json` in the daemon folder with the starter's id, kept across restarts, newest 500); Other is any other session. A child's own children are not the grandparent's: ownership does not chain.

| Op | Own | Child | Other |
| --- | --- | --- | --- |
| `session.start` | | | always a `session` card; the new session becomes a child |
| `session.say` | `bad_request` reason `usage` | free, 30 an hour per parent, then `failed` reason `busy` with `retryAfterMs` | a `session` card carrying the text |
| `session.halt` with `how` `stop` or `interrupt` | free | free | a `session_stop` card |
| `session.discard` | `bad_request` reason `usage` | free once the child is stopped, else `usage` "Stop that session first." | a `session` card |
| `session.resume` | `bad_request` reason `usage` | free for an ended Claude Code session on this Mac; starts `claude --bg --resume <id>` in its `cwd` and `config_dir` | a `session` card (`consent-session-resume {tool, folder, name}`); a Notchling Agent row resumes the same way, in the daemon |
| `session.continue` | `bad_request` reason `usage` (nothing chosen, or your own session), `bad_value` (no such lane), `not_yet` (a Codex or Antigravity target or same-tool resume, or an Antigravity source) | free for a child of the caller; starts the resume or the handoff session | a `session` card (`consent-session-continue`, plus the model, account and tool lines) |
| `session.choose`, `session.run`, `session.pick`, `session.browse`, `session.tune` | a `session` card | a `session` card | a `session` card |

A session in another organization than the caller's is refused with `forbidden` reason `other_organization` before any card. A start that carries a permission-skipping key (`permissionMode`, `permission_mode`, `skipPermissions`, `dangerouslySkipPermissions`, `flags`, `yolo`) is `forbidden` reason `never`: only the user skips prompts, in Notchling. A start into a folder Claude Code has not been told to trust shows "trusts this folder" on the card, and Allow trusts it (`folder.trust`) only if the start fails for that reason. `session.start` takes `tool` `claude` (the default) or `agent` (Notchling's own agent; `notchling` is the same word); `codex` and `agy` answer `bad_request` reason `not_yet`, and `effort` is refused for Claude Code. With `tool: "agent"` the call takes `endpoint` (the name of a saved endpoint, `agent.endpoints`; unknown is `bad_request` reason `bad_value`, field `endpoint`), `model` (one the endpoint listed, when it listed any; else `bad_value`, field `model`) and `mode` (`plan`, `ask` or `edits`, default `ask`). `mode: "full"` is `forbidden` reason `never` from an agent, as are the permission-skipping keys: only the user picks Full, in Notchling. `effort` and `message` are `bad_request` reason `usage` (the session takes no first message yet), and the folder is never offered for trust. The card adds `consent-session-endpoint {endpoint, host}`, `consent-session-model` and `consent-session-mode {mode}`. When the user allows it the daemon runs the app-tier `session.new` with `{folder, tool: "notchling", endpoint, model, mode}`, and the session runs in the daemon (see `control_ops.rs`): the reply is `{started: true, messageQueued: true, session: "notchling:<id>"}` and the session is not a child of the caller. With `terminal: true` on the call (`notchling session new --tool agent --terminal`; the card's change carries it) the daemon instead writes a private `.command` file in `<data>/agent-launch/` that runs `notchling agent <folder> --endpoint <name> --model <m> --mode <mode>` (never `--no-sandbox`, `--allow-http` or a key; the plain http policy comes from the saved URL and the key from the Vault, by the agent itself) and opens it in the user's terminal with `/usr/bin/open`; the file deletes itself when it runs. That reply is `{started: true}` with no session id: the session shows in the list once its transcript exists. `terminal` is refused (`bad_request` reason `usage`) for any tool but the Notchling Agent. Stop, interrupt, remove and resume of a `notchling:` row go through the same cards as for a Claude Code session (`session.say` goes through the Outbox, see below), and a row of another machine (`<node>/notchling:<id>`) is `not_yet` for every action. A remove of a working hosted session is `usage`. A resume of a `notchling:` row always opens a card from an agent, even for a session the agent started: the daemon releases the endpoint's key for the host, and only the user's own pick or Allow is that consent.

A `session` request is answered on the Mac only (a phone may Deny, never Allow); a `session_stop` request may be allowed on the Mac or the phone. The Inbox mirror keeps only Allow and Deny. A reply's text is on the card (in the untrusted box) and in the stored change while the request waits; once allowed it is in the session itself (its outbox until delivered, then its transcript), and nowhere else: it is in no event, no Audit entry, no daemon log line, no Inbox title and no mirror, and the store removes it from the row the moment the row closes, whether it was applied, denied, cancelled, expired, withdrawn or failed.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `session.start` | agent, acts | `{folder, tool?, model?, endpoint?, mode?, message?, dryRun?, consent?: {reason?, expiresInMs?, key?}}` | `{state: "waiting", request}`; a dry run replies `{dryRun: true, op, would: "ask", change, request, error: null}` |
| `session.say` | agent, acts | `{id, text, delivery?: "queue" \| "steer", dryRun?, consent?}` | `{free: true, action: "say", session, result}` or `{state, request}` |
| `session.unsay` | agent, acts | `{id, outbox}` | `{"unsaid": true}`; no card |
| `session.halt` | agent, acts | `{id, how: "stop" \| "interrupt", dryRun?, consent?}` | `{free: true, action, session, result}` or `{state, request}` |
| `session.discard` | agent, acts | `{id, dryRun?, consent?}` | `{free: true, action: "remove", session, result}` or `{state, request}` |
| `session.resume` | agent, acts | `{id, dryRun?, consent?}` | `{free: true, action: "resume", session, result}` or `{state, request}`; `{action: "resume", session, result}` for the app tier |
| `session.continue` | agent, acts | `{id, account?, model?, tool?, dryRun?, consent?}` | `{free: true, action: "continue", session, result}` or `{state, request}`; `{action: "continue", session, result}` for the app tier |
| `session.choose` | agent, acts | `{id, answers: [[option number, 1 based] or text, one per question], question?: {items: [{question, options, header?, multiSelect?}]}, dryRun?, consent?}` | `{state, request}` |
| `session.run` | agent, acts | `{id, command: "/name args", dryRun?, consent?}` | `{state, request}` |
| `session.pick` | agent, acts | `{id, number: 1 to 9, dryRun?, consent?}` or `{id, dismiss: true, dryRun?, consent?}` | `{state, request}` |
| `session.browse` | agent, acts | `{id, on: bool, dryRun?, consent?}` | `{state, request}` |
| `session.tune` | agent, acts | `{id, option, value, dryRun?, consent?}` | `{state, request}` |

A dry run never acts, opens no card and takes none of the 30 free messages an hour: where the call would be done free it replies `{dryRun: true, op, would: "apply", change, request: null, error: null}`, where it would open a card `would: "ask"` with the card's facts in `request`. It answers the same errors the real call would (`busy`, `usage`, `not_yet`). A `session.discard` of an Antigravity session, which has no remove, answers `bad_request` reason `not_yet` before any card, as any pair a tool cannot do does. A `session.start` card shows the model it was given in a fact line `consent-session-model {model}`.

The five ops after `session.discard` never run free, on a child, on the caller's own session or on any other: every call opens a `session` card, and the cards are answered on the Mac only. Each runs one app-tier op when the user allows it: `session.choose` runs `session.answer {id, answers, question}`, `session.run` runs `session.command {id, command}`, `session.browse` runs `session.command` with `/chrome` or `/chrome off`, `session.pick` runs `session.dialog_pick {id, title, number, label}` or `session.dialog_dismiss {id}`, and `session.tune` runs `agy.set_option {id, option, value}` for an Antigravity session, or `agent.set_option {id, config, value}` for a `notchling:` session whose `option` is `model`, `mode` or `effort` (another option is `bad_request` reason `bad_value`; `mode` `full` is `forbidden` reason `never` before any card, with "Only you can turn on Full."; a `model` is checked before any card, against the models the open host lists, or against the endpoint's list when the session is not open or is closing, and a host that is still loading answers `bad_request` reason `usage`; the others take a Claude Code session, and the wrong kind answers `bad_request` reason `not_yet`). The text on the card is the stored `change.message`: the command, the dialog title and option, `option = value`, or each question with the answer. `session.choose` takes the question from `question.items` or, without it, reads the one the session shows (`bad_request` reason `no_question` when none shows); `session.pick` reads the dialog the session shows when it is called (`no_dialog`, or `busy` while the session is typing) and stores its title and the option's label. Before the yes is applied the daemon reads the question or the dialog again and withdraws the request if the question's text or options, or the dialog's title or option label, are not the same any more. The store removes `message` and `question` from the row when it closes, and an agent never sees a `choose` card's `message` or `question`, open or closed.

A command, an answer, an option or a dialog option that loosens permissions or skips prompts is `forbidden` reason `never`, before any card: the commands `/permissions`, `/permission-mode`, `/allowed-tools` and `/permission` (a command with a space or tab after its `/` is `bad_request`, not a command); text that holds `bypassPermissions`, `skip-permissions`, `skipPermissions`, `skip_permissions` or `dangerously`; for an answer's chosen option, a dialog option or an Antigravity option, also `permission`, `bypass` or `yolo`. `session.permission` and `agy.permission` stay user-only.

The `notchling` commands (`session_cli.rs`): `notchling session new <folder> [--tool claude|agent|notchling] [--endpoint <name>] [--model <name>] [--mode plan|ask|edits] [--terminal] [--message <text>]`, `session reply <id> <text> [--steer]` (a text that starts with `! ` runs as a shell command in the session, the same as the Run button on a Chat code block; no separate op), `session unsay <id> <outbox>` (a free `session.unsay`), `session stop <id>` (or `session interrupt <id>`, the same row), `session remove <id>`, `session resume <id>`, `session continue <id> [--account <name>] [--model <name>] [--tool claude|codex|agy]`, `session answer <id> --answers <json> [--question <json>]`, `session command <id> <command>`, `session dialog <id> --pick <1-9>|--dismiss`, `session chrome <id> on|off` and `session options <id> <option> <value>`, with the common flags (`--reason`, `--wait` or `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run`, `--json`). A free action prints a sentence and exits 0; one that needs a card waits for it and exits by the request's state as `notchling consent` does. Reading a session's shell output or dialog, `session show`, and starting a Codex or Antigravity session, have no agent op yet.

## `job_asks.rs`

Job requests ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 5). An agent sends a job to a machine of its organization and follows it with `notchling dispatch`, `jobs`, `job` and `job tail|return|stop`. Every op needs the `cluster` switch on; with it off each answers `forbidden` reason `switch_off` and `ask: {command: "notchling switch on cluster", kind: "switch"}`, and a yes given before it went off is withdrawn.

| Op | Tier | Args | Answer |
| --- | --- | --- | --- |
| `cluster.dispatch` | agent, acts | `{machine, key, tool, cwd, code?: "send" \| "folder", model?, effort?, text?, command?, secrets?, delegate?, dryRun?, consent?}` | a `delegate` job runs as before; any other job opens a `dispatch` card: `{state: "waiting", request}`. With `code: "send"` `cwd` is a project folder on this Mac: Notchling reads its git remote (as `machines.remote` does), refuses a folder that has no repository or commits, and puts `source` (`github`, `git` or `bundle`) and `remote` (null for a bundle) in the reply, in the card's `change` and in the applied result; the card has a line for the code that goes along, naming the remote or saying it goes as a bundle. The job's folder on the machine is then the sent copy |
| `jobs.mine` | agent, read | `{}` | `{jobs: [...]}`: jobs this session sent in full (`own: true`), delegates it ran, and other jobs of its organization as `{id, own: false, state}`. A delegate whose `notchling delegate` process is gone, or that began more than 24 hours ago without an end, ends as `state: "lost"` with `endedMs` and no `exit`, when the daemon starts and on every `jobs.mine` and `jobs.get` |
| `jobs.get` | agent, read | `{id}` | an own job in full, another's `{id, own: false, state}`, a job of another organization `bad_request` reason `no_job` |
| `jobs.tail` | agent, acts | `{id, from?, dryRun?, consent?}` | own job: `{free: true, result}`; another's: a `job` card |
| `jobs.return` | agent, acts | `{id, dryRun?, consent?}` | own job: `{free: true, result}`; another's: a `job` card |
| `jobs.stop` | agent, acts | `{id, dryRun?, consent?}` | own job: `{free: true, result}`; another's: a `job_stop` card |
| `delegate.begin` | agent, acts | `{tool, folder}` | `{id}`; a verified session only; the caller's process id is kept while that process is alive, so a delegate whose process dies without `delegate.end` reads as `lost` |
| `delegate.end` | agent, acts | `{id, exit?}` | `{id, ended}`; own delegates only |
| `delegate.followup` | agent, acts | `{job, text, tool?, log?, flags?, dryRun?}` | `{exit, out, err, args}`; with `dryRun` `{dryRun: true, op, would: "run", args}` and nothing runs |

A `dispatch` card is always asked, for every tool (`claude`, `codex`, `agy`, `shell`), with or without secrets, and the Mac alone may allow it (`dispatch` and `job` are Mac only, `job_stop` is Mac or phone). The machine and every secret must be in the caller's organization: otherwise `forbidden` reason `other_organization`, before any card; an unknown secret is `bad_request` reason `no_secret`. The card shows the tool, machine, folder, whether the machine is online, the model and the secret names (`consent-job-*` fact lines); a prompt or command is `change.message` in the untrusted box and the store removes it when the request closes. `key` is the job's key as for any dispatch (the job id is `j-` and a hash of it) and also the card's idempotency key: the same key opens one card and sends one job. On Allow the daemon runs the dispatch itself at app tier (`job_live.rs`, the same path as the app's own, which asks nothing) and records the dispatching session in `daemon/jobs.json` (`job_book.rs`); that record is what makes a job "own". `--dry-run` is honored on every path: it opens no card, runs nothing and replies `would: "ask"` or `would: "apply"`. An unverified caller (a shell, an unverified peer) may not dispatch or tail, return or stop any job: `forbidden` reason `no_session`; a verified session with no organization counts as Personal, never as a wildcard; `jobs.get` of another organization's job is `bad_request` reason `no_job`. A `key` belongs to the session that dispatched it: another session reusing it is refused with `bad_request` reason `key_in_use` (and a card opened before that is failed at Allow), and the job book never overwrites an owner. A secret must be in the vault: `no_secret` otherwise. A `jobs.stop` of a job that ended is `bad_request` reason `job_ended`, and of one that is not a shell job on this Mac `not_yet`, both before any card; Allow checks the job's state and organization again. `jobs.mine` and `jobs.get` need the cluster switch like the other job ops. The job book keeps the last 500 delegate rows and the last 500 dispatch rows apart. A `delegate` dispatch stays free, but needs the cluster switch, a verified session and a machine (`node`) in the caller's organization, and a dry run runs nothing; a delegate carries no secrets (`bad_request`), so there is no secret check for it.

`delegate.followup` resolves `job` (a session id or a job id) against the delegate records of this Mac, like `notchling delegate followup`, and runs the result the way `delegate.run` does (a `RealDelegate`, depth 1): `args` is the `notchling delegate` argument list it ran. `tool` is needed when there is no record (`bad_request` otherwise, "Pass --tool"), `log` is trimmed to 12 KB of error lines and added to `text`, and `flags` takes the delegate flags a follow-up accepts (`--model`, `--effort`, `--folder`, `--write`, `--map`, `--timeout`, `--account`, `--commands`, `--session`, `--prompt-file`, `--out`, `--json`; never `--file`, `--tool` or `--`). A run needs a folder, from the record or `flags`, and a tool whose delegation switch is on (`forbidden` otherwise). `dryRun` only resolves; the CLI uses it to build its own run, so Claude jobs keep their account choice, and falls back to its own copy of the resolution when no daemon answers. A follow-up for a job on another machine (`notchling delegate followup <job> --machine <node> --folder <path> --tool <tool> -- <text>`) travels as `cluster.dispatch {delegate: ["followup", job, ...]}`: the home checks it as it checks a delegate (a folder, no `--write`, `--out`, `--prompt-file` or `--file`, no Codex, a timeout of at most 2100 s; the CLI puts `--file`'s trimmed log into the text first), and the node resolves it against its own records (`delegate.run`) before the same check.

`cluster.follow`, `cluster.return` and `shell.stop` stay app-tier (`INTERNAL`, app_ui); the agent ops `jobs.tail`, `jobs.return` and `jobs.stop` are their agent-facing forms. `notchling delegate` inside a Claude Code session calls `delegate.begin` and `delegate.end` best effort, so a local delegate shows in `jobs`.

Not built yet: the cross-machine rule of the design. A member's agent gets its card on the member's own Mac and the member's daemon then dispatches as the app does; the primary does not yet run a member's forwarded dispatch only after its own mirrored Inbox item says the Mac allowed it for the same scope hash (waiting at most 60 s for the mirror), and the Inbox item's source carries no scope hash for that check. That needs a `protocol/` addition first.

## `cluster_asks.rs`

Cluster admin requests ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 6). An agent changes the cluster only through one op, and the user says yes on a card.

| Op | Tier | Args | Answer |
| --- | --- | --- | --- |
| `cluster.admin.request` | agent, acts | `{action, args, reason?, expiresInMs?, key?, dryRun?, consent?}` | `{state: "waiting", request}`; with `dryRun` `{dryRun: true, would: "ask", change, request}` and no card |

Actions and their `args` (an unknown key is `bad_request`):

| Action | `args` | The app-tier op it runs on Allow |
| --- | --- | --- |
| `create` | `{name}` | `cluster.create` |
| `token` | `{}` | `cluster.join.token` |
| `invite` | `{node, name, canBeMaster?, acting?}` | `cluster.invite` |
| `member` | `{node, role?: "master"\|"worker", delegation?: bool}` (at least one) | `cluster.member.set` |
| `failover` | `{value: "on"\|"off"\|"30m"\|"1h"}` (`on` is `30m`) | `cluster.failover.set` |
| `main` | `{session, on?: bool}` (default on) | `cluster.main.set` |
| `allow` | `{node, names: [secret]}` (an empty list allows none) | `cluster.allow.set` |
| `remove` | `{node}` | `cluster.remove` |
| `move_home` | `{node}` | `cluster.move_home` |
| `move_now` | `{}` | `cluster.move.now` |

`promote`, `take_back` and `continue_here` are user-only: `forbidden` reason `never`, before any card. Refusals, all before a card: `forbidden` reason `no_session` (a caller in no verified session, so a shell cannot request any action), `switch_off` (the `cluster` switch is off; the error carries `ask`), `other_organization` (the machine or a secret is in another organization than the caller's; a verified session with no organization counts as Personal; a cluster is owned by the organization of its primary, so `token`, `failover`, `main` and `move_now` need the caller's organization to be the primary's, and `move_home` needs both the primary and the target in it; the organization of a machine in another organization is checked before any ssh to it, so a wrong node id is never a way to learn about it), `unknown_owner` (the daemon cannot say which organization a machine is in, so it never guesses Personal: only the user can change it, in the app. A machine other than this Mac is resolved by its node id: its name must match exactly one machine in Machines and, at request time, that machine must report that node id over ssh. A name that is in no machine, in two, or in a machine that is another node is `unknown_owner`, and so is a primary that is no member. The primary or target that is this Mac itself needs no registry entry and no ssh: it is in this Mac's own organization, which is Personal, and `unknown_owner` only when the organizations document cannot be read. Every action that names the primary's organization, and every `member`, `allow`, `remove` and `move_home` target, is checked this way); `bad_request` reason `no_cluster` (this Mac is in no cluster), `already_in` (`create` while in or joining a cluster, `invite` of a machine already a member or with the name or id of a member), `no_machine` (the node is not a member; for `invite`, the name is no machine in Machines), `wrong_node` (for `invite`, the machine named does not report the `node` given as its own id, checked over ssh with `notchling cluster status --json`, so its organization and address are the node's own and never a name's chosen by the caller; the probe goes to the address Machines would use for that machine: with one address that address, with several the first that answers an ssh check, and never `refused.invalid`; choosing the address and the probe share one 5 second budget, so a request, with at most two probes, ends well inside the command line's 15 second wait, and no lock is held while it waits; the address shown on the card is the machine's first address in Machines, read from local state, and Allow never routes or probes), `on_home_only` (`main`, asked on a machine that is not the primary: only the primary holds the list of main sessions, so a client cannot plan against it), `already_set` (nothing would change), `bad_value` (a name that is too long or has control characters, a primary that cannot be primary). `stale` (bad_request) also answers a request when the cluster changed, or this Mac joined or left one, while the request was being checked: the cluster's id is read again right before the card opens. A request keyed by `consent.key` and asked again by the same session returns the first request, whatever the cluster is by then; the key's digest covers only the action and the args as given, never what they would change, and the same key for other args is `bad_request` reason `key_reused`.

The request is a `cluster` card, Mac only: a phone's answer is not taken. `change` holds the action, the machine, `args` and `apply {op, args}`. The card shows the cluster, the machine (name, address, organization), the role or setting before and after, and for `allow` each secret name (`consent-cluster-*` fact lines). On Allow the app calls `change.apply.op` with `change.apply.args` and `consentId`; the daemon refuses a call whose op and args differ from the stored `apply` (`forbidden` reason `needs_consent`), takes the id once and only for the app, checks the cluster switch and the plan again from local state only, with no ssh: the machine is still in Machines exactly once, its address and organization are the ones on the card, the node is still not a member (for `invite`), and every fact line the card shows, including the cluster's id, is the same (`forbidden` reason `stale` if the cluster, its id, an address, an organization or the rest changed, or the switch went off), reads the cluster's id once more right before the op runs, and then runs the op. A wide change (`token`, `failover`, `main`, `move_now`, `move_home`) keeps the primary's node, machine, address and organization in `change.primary`, so a primary that moved or changed organization stales the card. The node id was probed when the card was asked and Allow does not probe again, so a flaky ssh never stales a card. Every plan carries `clusterId`, so a card for one cluster never applies to another. The daemon looks at a call to one of these ops that carries a `consentId` before it forwards anything: on a client Mac the row is rechecked here, an id that is no local `cluster` row is refused (`forbidden` reason `needs_consent`) and never forwarded, and the primary never sees the id. The one exception is `cluster.member.set` with `desired`, which the primary's app sends for a Worker's switch request, citing a row that lives on the Worker. The card is dropped when Deny, expiry or `consent.cancel` closes it.

An invite's join token is a handover result: the app's `cluster.invite` returns it, the daemon keeps it in memory only and gives it once, as `handover.token` (with `expiresMs`), on the next `consent.get` of the asking verified session; the handler compares the identity of the `consent.get` caller, not the stored row, so no other session, unverified caller or shell gets it. It is never in the row, an event, the Inbox, the card, the activity or the audit log, and a restart loses it (it expires in 10 minutes anyway; the agent asks again). The same holds for the `token` action. `cluster.side_copy.hide` stays internal (`app_ui`).

The `notchling` words (`cluster_admin_cli.rs`): `notchling cluster create <name>`, `token`, `invite --node <id> --name <name> [--role master|worker] [--acting on|off]`, `member <node> [--role master|worker] [--delegation on|off]`, `failover on|off|30m|1h`, `main <session> [on|off]`, `allow <node> <secret>...`, `remove <node>`, `move-home <node>`, `move-now`; each takes `--reason`, `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run` and `--json`. With `--no-wait` the command prints the request id; `notchling consent <id>` from the same session later shows the state and, once, the join token. `notchling cluster join --token-stdin` stays as it is.

## `account_asks.rs`

Account and lane requests ([design](superpowers/specs/2026-11-21-agents-first-design.md), Phase 7). An agent changes accounts and lanes only through one op, and the user says yes on a card. `lanes.summary` is the matching free read.

| Op | Tier | Args | Answer |
| --- | --- | --- | --- |
| `accounts.request` | agent, acts | `{action, args, reason?, expiresInMs?, key?, dryRun?, consent?}` | `{state: "waiting", request}`; with `dryRun` `{dryRun: true, would: "ask", change, request, error: null}` and no card |
| `lanes.summary` | agent, read | `{}` | `{organization, lanes: [{id, account, name (masked email), sessions, needsLogin}]}`; a caller in no verified session gets `{reason: "no_session", lanes: []}` |

`lanes.summary` answers even while the `accounts` switch is off, never opens a row and is never recorded as `op.called`. It lists only the lanes whose account is in the caller's organization by the strict owner rule below; `id` is `lane-` and 16 hex digits of HMAC-SHA256 over `lane\0` and the lane's name under the same key file as account ids, `account` is the account's opaque id, `name` is the account's masked email, and `sessions` counts the agents running in the lane. No lane name, path, email or raw account id is in the reply.

Actions and their `args` (an unknown key is `usage`; ids are `acct-` or `lane-` and 16 hex digits, anything else is `bad_value`; the tool word is `agy`, which `change` and `facts` call `antigravity`):

| Action | `args` | The app-tier op it runs on Allow |
| --- | --- | --- |
| `switch` | `{account}` (the tool is found from the id) | `accounts.switch` (Claude Code), `providers.switch` (Codex, Antigravity). A Claude Code account that a lane uses swaps with the main login on one card: `change.laneMove` is `{lane, from, to}` (opaque ids), the apply args carry `laneTo`, `lane` and `before`, the facts add `consent-lane-name`, `consent-lane-switch` and `consent-lane-sessions`, and `result.laneMove` repeats it only when the reply says the lane moved |
| `add` | `{tool: "claude"\|"codex"\|"agy"}` | `accounts.add.begin`, `providers.add.begin` |
| `remove` | `{account}` | `accounts.remove`, `providers.remove` |
| `move_all` | `{to: <account>\|"main"}` (Claude Code only) | `accounts.move_all` |
| `move` | `{session, to: <lane>\|"main"}` (Claude Code only; a session on another machine, `node:`, is `bad_value`) | `session.move` |
| `refresh` | `{account}` (Antigravity only, an account that is not in use) | `providers.refresh` |
| `lane_create` | `{account}` | `lanes.create` |
| `lane_remove` | `{lane}` | `lanes.remove` |
| `lane_switch` | `{lane, account}` | `lanes.switch` |
| `lane_restart_service` | `{lane}` | `lanes.restart_service` |

Claude Desktop ids never match: they are refused with `no_account`.

A `refresh` card ends with the same redacted `trace` that `providers.changed` carries: in `result.trace` when it ends done, and in `error.trace` (next to `error.code`) when it fails. Its keys are `agy_version`, `form`, `exit`, `millis`, `token_files` (names only), `access_token_changed`, `expiry_changed`, `refresh_token_changed`, `identity_ok`, `live_unchanged`, `turns`, `tokens`, `conversation_empty`, `rotation_saved`, `left_behind`, `error` (the refresh code, or null) and `detail`. `detail` is set only when the read failed: agy's own error line (the first stderr line that names a sign-in, eligibility or network failure, else the first non-empty stderr line, else the `error` of its JSON output), at most 160 characters, with every email replaced by `<email>`, every absolute path by `<path>` and any run of 20 or more of `A-Za-z0-9_-./+=` by `<redacted>`; null otherwise. The trace never holds a token, an email or a path. `notchling accounts refresh <account> --json` prints it.

Refusals, in this order and all before a card:

- `bad_request` reason `usage`: no `action`, an unknown action, a wrong shape, or a `reason` over 300 characters. `bad_value` for a malformed id, tool or session.
- `forbidden` reason `no_session`: a caller in no verified session with an organization, so a shell cannot request any action.
- `key_reused` (`bad_request`): the `key` was used before for a different action or args. The digest is over the action and args only, so another reason or expiry replays the first request, and the lookup comes before any planning.
- `no_account`, `no_lane`, `no_agent` (`bad_request`): no account, lane or session here has that id.
- `forbidden` reason `unknown_owner`: the daemon cannot say which organization an account is in. Ownership comes from the `Organizations` listing for the tool and never defaults to Personal: a closed view, a listing that cannot be read, an account the listing does not name and an organization id the document does not know are all `unknown_owner`. A listed account with no organization field is Personal by design. Only the user can change it, in the app.
- `forbidden` reason `never`, field `never: true`, "Only you can do this, in Notchling.": something the change touches is in another organization. This covers the target account, the account in use before, the lane's account and, for `switch` of the main login, `move_all` and `lane_switch`, the folder of every session running on that login or lane. `add` checks no owner: the new account joins the caller's organization.
- `forbidden` reason `switch_off`: the `accounts` switch is off; `move`, and `move_all` when jobs would move, also need `acting` (the error carries `switch` and `ask`).
- `bad_request` reason `already_set` (nothing to do), `in_lane` (a `switch` to a lane's account when no other signed-in account of the organization is free to take the lane, or a `remove` of a lane's account), `in_use` or `main_login`, or `forbidden` reason `busy` or `signed_out` (the account needs a new sign-in, in Notchling): the precondition for that action does not hold, for example `remove` of the account in use is `in_use`, `lane_create` for the main login is `main_login`, `lane_remove` while sessions run in the lane is `in_use`, and `add` while a sign-in for that tool is under way is `busy`. A Codex or Antigravity account Notchling cannot switch to is `bad_value`.

Planning makes no slow or outward call: it reads only the saved accounts, the lanes, the providers' state, the agents, the organizations and the switches, never the Keychain, `ps` or the network. A dry run opens nothing, runs nothing, follows nothing and writes nothing.

The request is an `account` card, Mac only: a phone's answer is not taken, though a phone may Deny. `request` holds `{op: "accounts.request", action, digest}`; `target` is `<action>:<id>`, for example `switch:acct-2222222222222222`, `add:codex`, `move_all:main`. `change` holds the action, the tool, the organization, `args`, every id the apply depends on (the target, the account in use before, the lane's account and the agents that move) and `apply {op, args}` with opaque ids. The card shows the tool, the account by its masked email, the organization and the change (`consent-account-*` fact lines); if the mask comes out empty the opaque id is shown. On Allow the app calls `change.apply.op` with `change.apply.args` and `consentId`; the daemon refuses a call whose op and args differ from the stored `apply` (`forbidden` reason `needs_consent`), takes the id once and only for the app, checks the switches and plans again from local state only (`plan.change` and `plan.facts` must equal the stored ones, otherwise the use is withdrawn and the call is `forbidden` reason `stale`), resolves the opaque ids to raw ids once more right before the op runs (a miss is `stale`) and runs the op. A call that cites a row that is not an `account` row is claimed and refused with `needs_consent`.

The stored `result` holds opaque ids and counts only: `{action, done: true}` plus `account` (`switch`, `add`), `tool` (`add`), `moved` and `errors` (`move_all`) or `lane` (`lane_create`).

Slow endings. An `add` and a slow op leave the row `applying` until the daemon sees how it ended: the room the account and provider ops publish to is tapped, and a follow table (in memory only; a restart withdraws `applying` rows) matches the ending event.

| Follow | Ends on | Applied | Failed | Withdrawn |
| --- | --- | --- | --- | --- |
| `add` Claude Code | `accounts.add.ended` for the sign-in's `login`; a reply with no `login` fails the row at once | `added`: the result's `account` is the new account's opaque id | `cancelled`, or `failed` before the limit | `failed` at the sign-in limit (10 minutes), or no ending 30 seconds after it |
| `add` Codex, Antigravity | `providers.changed` with `reason: "add"` for the provider and the `attempt` of the reply; an event of another attempt, or with none, never ends it, and a reply with no `attempt` fails the row at once | `done`: the new account is the one account this attempt stored; none or several: null, and null when the daemon kept no record | `cancelled`, or `failed` before the limit | `failed` at the add limit (15 minutes), or no ending 30 seconds after it |
| ticket (an op that answers `{state: "working", ticket}`) | `accounts.done` for the reply's `ticket` | `ok: true` | `ok: false` | no ending in 330 seconds |
| provider switch, provider remove | `providers.changed` with `reason: "switch"` or `"remove"` for the provider | `done` or the event | `failed` | no ending in 330 seconds |

The sign-in URL exists only in the reply to the app; it is never stored in a follow entry, a row, an event, the Inbox or a log. A new account joins the caller's organization: when it is listed with no organization and the caller's organization is not Personal, the daemon places it with `Organizations::set_organization` before the result is written. An account that was already listed in another organization is never moved; the result's `account` is then null.

The `notchling` words (`accounts_cli.rs`): `notchling accounts switch <account>`, `add claude|codex|agy`, `remove <account>`, `refresh <account>` (Antigravity, an account not in use), `move-all <account>|main`, `move <session> <lane>|main`, `notchling lanes create <account>`, `lanes remove <lane>`, `lanes switch <lane> <account>`, `lanes restart-service <lane>`; each takes `--reason`, `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run` and `--json`. `notchling lanes list` reads `lanes.summary` and `notchling accounts` stays the read of `accounts.summary`. The done line is `Done: <words> (the user said yes).`, then `New account: <id>`, `Moved: <n>, errors: <n>` or `Lane: <id>` when the result has one. A slow `accounts add` exits 6 when `--timeout` runs out, and the agent follows the request with `notchling consent <id>`. The thirteen app ops (`accounts.switch`, `accounts.add.begin`, `accounts.remove`, `accounts.move_all`, `lanes.create`, `lanes.remove`, `lanes.switch`, `lanes.restart_service`, `providers.switch`, `providers.add.begin`, `providers.refresh`, `providers.remove`, `session.move`) stay app tier and are listed as `app_ui` in `docs/agent-paths.md`.

## `tailscale_ops.rs`

The one op that changes which Tailscale network this Mac is on. It is app tier only: an agent or the `notchling` command line gets `forbidden`, and the group checks the caller's tier again itself. The app sends it only from the Switch Network button, after a confirm that says the other network drops. Nothing switches by itself.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `tailscale.switch` | app | `{tailnet}` | `{switched, tailnet}`: `switched` is false when that network is already the active one |

`tailnet` is the Tailnet or Account column of `tailscale switch --list`. The daemon reads that list, finds the network, and runs `tailscale switch <id>` (the CLI is the Tailscale app's own, or `tailscale` on PATH). A network that isn't in the list is `bad_request`; a refusal by the CLI is `failed` with its first line.

## `vault_ops.rs`

E9 in the daemon: the Secret Vault as a service of its own, behind the `vault` switch
(decision 0007: the vault is a separate service inside the daemon, with its own checks).

While the switch is off (every start, until the app's `settings.set_switch`), every op below
answers `forbidden` with [`VAULT_OFF`], nothing reads the Keychain item or the list, values
read earlier are dropped, and no socket beyond the daemon's own is bound.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `vault.find` | agent | `{query?}` | `{entries: [Entry], saved: ["github (api.github.com)", …]}` |
| `vault.use` | agent | `{names: [..], argv: [program, args..], folder (absolute), env?: {NAME: text}, command?}` | `{exit, stdout, stderr, cut}`: the daemon runs `argv` (one item runs through `sh -c`) in `folder` with only `env` and the secrets in its environment, stdin empty, its process group ended when it exits, after 30 minutes or when the vault switch goes off (exit 125); `stdout` and `stderr` are base64 of the output with every form of each value hidden as `[secret:name]`, at most 300 KiB each (`cut` when more). Never a value. A call without `argv` (an older client asking for values) is refused `forbidden` with reason `values_retired`; `command` is ignored, the approval shows the command made from `argv` |
| `vault.request` | agent | `{name, kind?, url?, note?, how?, expires?, reason?}` | `{entry: Entry}` once saved |
| `vault.list` | app | `{}` | `{entries: [Entry]}` |
| `vault.save` | app | `{entry: Entry, value?: {username?, secret}, replacing?: name, request?: id}` | `{entry, answered}` |
| `vault.remove` | app | `{name}` | `{removed}` |
| `vault.admin` | app (the Notchling app only) | `{name, machine}` | `{secret}` |
| `vault.approval.answer` | app | `{id, decision: "deny"\|"once"\|"always", for: "8h"\|"1d"\|"7d" (always only, required), digest (required with once and always), note? (deny only)}` | `{answered}`; `always` without `for` is refused (reason `always_needs_end`); `once` or `always` without `digest` is refused (reason `needs_digest`), so a client that does not send it can only deny; a `digest` that isn't the pending event's is refused as changed. An approval ends without an answer when its caller hangs up, and an Always Allow given for `vault.admin` is kept apart from agent use: it is held in memory for that entry and machine only and never sets the entry's `allowUntil` |
| `vault.request.cancel` | app | `{id}` | `{answered}` |
| `vault.pending` | app | `{}` | `{approvals: [..], requests: [..]}`, the pending events below |

The list is the `daemon/vault` document in `notchling.db` (the daemon's own `vault.json`
moves in once; the Swift app's stays its own); `Entry` is its shape: `{name, kind, note, url?, howTo?, expires?, userVar,
secretVar, ask?, updated}`. No reply but `vault.admin`'s carries a value, and no event ever does. `vault.admin` is the app's read of one entry's password for a machine's sudo step (Machines, Use From Vault): the same switch, Ask me first and `vault.secret_used` audit as `vault.use` (reason `sudo on <machine>`), refused to every client but the Notchling app.

**Approval.** `vault.use` of an entry marked ask-first publishes `vault.approval.pending {id,
names, entries, command, folder, verified, revisions, fields, digest, session?}` on the `vault` topic (`command` and `folder` as the
caller claims them, `verified` what the kernel says about it: see [`crate::vault_caller`]), which only the app tier may follow, and
waits up to [`APPROVAL_WAIT`] for `vault.approval.answer`. The id is 128 random bits. The
answer must come from an app-tier client that said hello as the app; an agent-tier client is
refused by the server before this module sees the call. With no app following `vault` the use
is denied at once, and a wait ends denied when the app leaves, the switch goes off or the
daemon stops. An answer is for that one wait only. After it the entries are read again and a use whose entries changed revision is refused as changed. Always Allow (Mac only; the Inbox and the phone never offer it) leaves ask-first on and records `allowUntil` and `allowRev` on those entries: no asking until then, and none past it or once the entry's revision changes. A new entry asks first unless saved with `ask: false`. A denial is `needs_approval`
("The user didn't allow it."), which `notchling secret` exits 3 on.

**Requests.** `vault.request` publishes `vault.request.pending {id, request, entry, existing,
revision?, changes, verified, session?}` (the form, filled in: an existing entry with the passed fields laid over it, and what
that changed) and waits up to [`REQUEST_WAIT`] for the app's `vault.save {…, request: id}` or
`vault.request.cancel {id}`. A cancel is `needs_approval` ("The user cancelled.").

A `secret_request` saved through `vault.save {consentId}` may carry another name than the one asked for: the user can retype it on the form. The request ends `applied` with `result: {entry, savedName, requestedName}`, so the agent reads `savedName` and uses that name; `notchling secret-request` prints it. A name that another secret already holds is refused with reason `name_taken` and the request, with any twin the save would have answered, stays open for another name, also when the name was taken while the save ran. The save is checked against the state of the secret the form was opened on, never the state a newer request recorded. When the request is not open any more and the same session has a newer open request for the same name recorded against that same state, the save answers the newer one, and any other open request of that session for that name and that state is answered with the same result; a request recorded against another state is left open. `revision` is the revision of the entry the form was recorded against (null for a new secret): the app shows twins as one form only when `existing` and `revision` both match, the rule the daemon answers by. A refusal that says the request ended carries `data.state` (`expired`, `cancelled`, `denied`, `withdrawn`, `applying`, `changed`).

`session` is the Claude Code session id of the asking process and is present only when the daemon can vouch for it: `sessions/<pid>.json` names a process on the caller's tree whose resolved executable is an installed Claude (`~/.local/bin/claude`, `/usr/local/bin/claude`, `/opt/homebrew/bin/claude`, anything under `~/.local/share/claude` or `~/.claude/local`), so a process merely named claude, a symlink or a file planted for a shell is ignored. The app puts a card in that session's Chat only when exactly one row carries the id and the caller's verified folder is inside that row's folder or worktree; any other ticket opens the sheet. `verified` is the same kernel lineage as on approvals and the app shows it on both. The remaining limit: an agent inside a real Claude session in the same folder can still ask as that session (and one in another session of the same folder as that one), because the daemon holds no launch record to tell them apart; a card is a convenience placement, never a grant, and Allow still needs a click.

`session` is the Claude Code session id the asking process runs under, found the way `ask` finds it; it is left out when no session is known (a job's grant, a machine's sudo step, a shell), and the app then shows the prompt as a sheet instead of a card in that session.

**Reconnecting.** `vault.pending` answers the `vault.approval.pending` and
`vault.request.pending` events of the waits still open, oldest first, as they were sent: an
app that (re)connects asks it after following `vault`, so nothing that waits for the user is
missed.

Errors carry names and fixed texts only: never a value, never a parse error that could quote
one. Agent-tier calls are recorded as events here (the op's kind, the peer's executable, the outcome and the
names used); the server records every app-tier call that is not quiet.

## `versions_ops.rs`

Version sync, phase 1 ([design](superpowers/specs/2026-11-13-version-sync-design.md)): what the Mac has
installed, read from files. The daemon starts no tool to read a version; the one exception is
`agy --version`, run at most every 10 minutes (and never from a `versions.get`), because no file names
agy's version.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `versions.get` | agent | `{tool?}` | `{tools: [{tool, installed, method, path, problems, running, reference, usable, failed, check}]}` |
| `versions.workers` | app (quiet) | `{}` | `{workers: {<machine>: {tools: {<tool>: ToolState}, atMs}}}` |
| `versions.check` | app | `{tool}` | `{started, running}` at once; the result comes as `versions.checked` |
| `versions.latest` | app (quiet) | `{tool}` | `{latest, at}` or `{latest: null, at, error: "couldn't reach <host>"}` |
| `versions.update_local` | app, `install` switch | `{tool, to?}` | `{started, running}` at once; the result comes as `versions.updated` |

- `tool` is `claude`, `codex`, `antigravity` or `notchling`; the name `agy` is read as `antigravity`
  and answered as `antigravity`. Without `tool` there is one row per tool, in that order.
- `installed` is `null` when the tool isn't found, else `{version, sha256}`: `version` is `null` when
  it can't be told (agy before its first answer, a damaged `package.json`), `sha256` is the binary the
  launcher resolves to. `method` is `native`, `standalone`, `npm`, `brew`, `apt`, `release` or
  `unknown` (`null` when not installed). `problems` holds `{kind: "two_installs", other: <method>}` and
  `{kind: "cant_tell"}`. Notchling's own row is the daemon's version and its own executable.
- `running` is `[]` until phase 4. `reference` is `null` or `{version, sha256, result, partly, at,
  unchecked}` (`result` is `partly` for every check built so far, `partly` is `result == partly`);
  `usable` is true only when the installed version and binary (SHA-256) are the ones the reference
  checked; `failed` is `[{version, part, at, why}]` (`part` is `version`, `doctor`, `exec_flags`,
  `transcript` or `self_test`; `why` is fixed text the daemon writes, never tool output); `check` is
  `null`, `{running: true}` or the last result as `versions.checked` carries it.
- `versions.check {tool}` runs the smoke check: files and flags only (`<tool> --version`,
  `claude doctor`, `codex exec --help`, then Notchling's readers in strict mode over the newest 20
  transcripts or rollouts, each at most 4 MB; Notchling's own check is in process). It starts no session,
  opens no pty, sends no turn and writes nothing under `~/.claude`, `~/.codex` or `~/.gemini`. A new
  version or binary is checked by itself after a rescan; a failed version is checked again only by this
  op. `{started: false, running: true}` when that tool's check is already running, `{started: false,
  running: false}` when checks are off (a fixture root) or the tool has no known version. A check that
  can't tell (a command didn't start or timed out) is tried once more after 2 minutes, then fails with
  part `version`. Every result is `partly`: nothing in the check sees screens, dialogs or turns.
- `versions.latest` reads the vendor's newest version with `curl --proto =https -fsSL --max-time 10` through
  the launcher: Claude Code's `releases/latest` file, npm's `@openai/codex/latest` and Antigravity's manifest
  for this Mac's platform. The answer is kept an hour (a failed read 5 minutes); `versions.get` rows carry
  the kept one as `latest`. Notchling has none (its check stays in the app's update check). The error names
  the host and nothing else.
- `versions.update_local` runs the method's own update on the Mac: `claude update`, `npm install -g
  <package>@latest`, `brew upgrade --cask <cask>`, Codex's installer, `agy update`. With the `install`
  switch off it answers `forbidden` with the switch's off message and starts nothing. `to` is Go Back: only
  the newest seen version below the installed one that hasn't failed, only where the method can install an
  exact version (`claude install <v>`, `npm install -g <package>@<v>`, Codex's installer with
  `--release <v>`); the same version is `goBack` in the `versions.get` row (`null` when there is none or the
  method can't pin). A second update of one tool while it runs answers `{started: false, running: true}`.
  `versions.updated {tool, from, to, ok}` follows, then a rescan checks the new version. The `versions.changed`
  fact records the cause `user_update` (or `rollback` for Go Back) when the daemon ran the update.
- `soak` is `null` or `{since, turns, unknown, line}`: every 10 minutes the daemon runs the strict pass over
  transcripts written since the reference and keeps the highest count it has seen of turns and unknown
  lines written by the reference's version (`line` is "Since 2.1.324: 14 turns read, nothing unknown").
  A new reference starts a new soak. It is shown and gates nothing: it never changes a reference or a result.
- `versions.workers` is what Machines saved in `notchling.db` (`versions/workers`), read back through the
  typed `WorkerTools`, so a field that isn't part of it never reaches a client. `ToolState` is
  `{state: "notInstalled"}` or `{state: "installed", version, method, path}`.
- Topic `versions` (agent tier): `versions.changed {tool, installed}` when a rescan finds a different
  version or binary; `versions.checked {tool, version, result, failedPart, why, unknownCount, unchecked,
  at}` when a check finishes, `versions.updated {tool, from, to, ok}` when `versions.update_local` ends (`result` is `partly`, `failed` or `cant_tell`). Rescans follow
  `platform::watch` on the install folders and run every 10 minutes.
- A version seen for the first time in a data folder is a `tool.version_seen` event (the tool and the
  version, never a path or free text). The other facts (a change, a check, a drift, a self-update, a failed
  load) are not recorded yet: the registry has no kind for them.

## `codex_children.rs`

The Codex child index: which rollouts are subagents of which thread. The daemon keeps `<data>/daemon/codex-children.db` (SQLite, one row per rollout: path, size, mtime, thread, parent, depth, nickname, role, start time) from a backfill of the newest 30 day folders and `platform::watch` on `<codex>/sessions`; a rollout whose size and time are unchanged is never read again, and a day's rows for files that are gone are swept when the day is read again. Deleting the file costs one backfill.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `codex.children` | app (quiet) | `{thread}` | `{children: [{path, thread, parent, depth, nickname, role, started}]}`, oldest first; an unknown or empty `thread`, or the index not open yet, answers `{children: []}` |

Read only, no switch. With no daemon (a fixture root, a `--render`) the app reads the parent's day folder and the next one itself.

## Phase 8: machines, Set Up, Cost Profile, updates

These ops exist in the registry and answer `unimplemented` ("is not built yet") until their lane fills them. Their names, tiers and the consent kinds are fixed.

| Op | Tier | Args | Reply |
|---|---|---|---|
| `machines.list` | agent, read | `{}` | the machines of the caller's organization; each has `projects: [{name, remote, host, folder}]` for the projects its worker settings hold (`remote` and `host` null when the name isn't a repository Notchling can reach) |
| `machines.check` | agent, read | `{machine?}` | reach, tools and versions of a machine of the caller's organization |
| `machines.plan` | agent, read | `{machine}` | what a machine's setup steps would do; nothing changes |
| `machines.peers` | agent, read | `{}` | the machines the Tailscale network lists |
| `machines.remote` | agent, read | `{folder}` | where a project folder's code lives and how a job would carry it: `{repo, kind: github\|git\|none, flow: github\|git\|bundle\|null, remote?, remoteName?, host?, branch?, root?, why?}`; `flow` is `null` and `why` says so when the folder can't be sent; a password in the address is dropped |
| `network.list` | agent, read | `{}` | Tailscale networks: opaque id, name, active; emails masked |
| `machines.request` | agent, acts | `{action, args, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `install.request` | agent, acts | `{parts?, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `cost.request` | agent, acts | `{action: "apply" \| "undo" \| "profile", args, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `versions.request` | agent, acts | `{tool, to?, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `embed.request` | agent, acts | `{model, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `agent.endpoints` | agent, read | `{}` | `{endpoints: [{name, preset, url, host, keyless, entry, owned, models, probe, updated}]}`; never a key |
| `agent.endpoint.test` | agent, acts | `{name, model?}` | `{name, endpoint, probe, models}`; the probe is stored |
| `agent.endpoint.request` | agent, acts | `{action: "add" \| "update" \| "remove", name, preset?, url?, vaultEntry?, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `agent.endpoint.save` | app | `{name, preset?, url?, vaultEntry?, key?, probe?}` or `{consentId, ...}` | `{saved, created, endpoint, probe, models}` |
| `agent.endpoint.remove` | app | `{name}` or `{consentId, name}` | `{removed, name, entryRemoved}` |
| `agent.mcp.list` | agent, read | `{}` | `{servers: [{name, kind, summary, secrets, approved}]}`; never a secret value |
| `agent.mcp.request` | agent, acts | `{action: "set" \| "remove", name, server?, replace?, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `agent.mcp.set` | app | `{name, server, replace?}` or `{consentId, name, server, replace?}` | `{saved, created, server}` |
| `agent.mcp.remove` | app | `{name}` or `{consentId, name}` | `{removed, name}` |
| `claude.mcp.list` | agent, read | `{project?, name?}` | `{servers: [{name, scope, kind, summary, state, reason}], logins: [{name, state, url?, reason?}], presets: [{id, name, url, signIn}]}`; with `name` `{server, logins}`; `state` is `connected`, `needs_sign_in`, `pending_approval`, `failed` or `not_checked`; never a secret value |
| `claude.mcp.request` | agent, acts | `{action: "add" \| "remove" \| "login", name?, spec?, preset?, scope?, project?, reason?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}` |
| `claude.mcp.add` | app | `{spec, project?, scope?}` or `{preset, project?, scope?}`, each with `consentId?` | `{added, name, scope, kind, state, signIn}` |
| `claude.mcp.remove` | app | `{name, scope?, project?}` or with `consentId` | `{removed, name}` |
| `claude.mcp.login` | app | `{name, project?}` or with `consentId` | `{name, state: "waiting"}`; poll `claude.mcp.list` for `logins` |
| `cluster.add` | agent, acts | `{machine, consent?, dryRun?}` or `{address: "user@host", name?, sshKey?, consent?, dryRun?}` | `{state: "waiting", request}`; with `dryRun` `{dryRun: true, op, would: "ask", change, request}` and no card |
| `cluster.add.status` | agent, read | `{machine?, id?, waitMs?}` | `{id, machine, state, steps: [{id, title, state, status, reason, text}], health, request}`, or `{run: null}`; `status` is `done`, `waiting` or `failed` and `reason` is the failure text or `null`; `health` is `{member, reachable?, version?, state?, line}` read from `cluster.status` |
| `machines.update` | agent, acts | `{machines?, consent?}` | `{id, state: "waiting", run, request}` |
| `machines.update.status` | agent, read | `{id?, waitMs?}` | `{id, state, run, request?}` |
| `machines.apply` | app | `{consentId, ...}` | the app applies a `machine` card |

`cluster.add` joins one machine of the agent's organization to the cluster on one card. It needs a verified session (`no_session`), the Machines switch (`switch_off`) and the Cluster switch (`switch_off`, with `ask` naming `notchling switch on cluster`), and refuses a machine of another organization (`never`), a request that gives both `machine` and `address` (`bad_request`) and a machine with no join step left (`no_plan` or `nothing_to_join`). It first checks the machine (read only), then plans every step the machine still needs, the join among them, and opens one `machine` card with action `cluster_add`: the machine's user, each step with the commands it runs, and the administrator access the plan needs. One Allow runs the whole plan inside the daemon through `machines.apply`; a plan that changed since the card (a new step, or a Tailscale sign-in or a login step in it) is `stale` and runs nothing, so a step outside the plan asks again. The join token is made and used inside the daemon and never reaches the agent or the CLI. `cluster.add.status` reads the latest cluster add of the session, optionally of one `machine` or `id`, with each planned step's last result; `waitMs` (up to 25000) waits for the card to close. The CLI is `notchling cluster add <machine>` and `notchling cluster add status [<machine>]` (or `--status`), each with `--json`. With `address` (`user@host`, the CLI's `notchling cluster add <user@host> [--name <name>]` or `--address`) the machine need not be in Machines: the same card adds it (the checks and the generic-name refusal of `machines.request add` apply, a name already taken is refused), turns Cluster Node on for it, and lists every step the machine may need, each marked as run only if the check after adding finds it needed. Cluster Node is a setting of the machine's entry in Machines on this Mac (the node steps install and start the daemon over ssh), so a machine whose Cluster Node is off gets it turned on in the same plan. After the Allow the daemon adds the machine, checks it and runs the steps it needs; a step the card did not list, or an admin need above the card's, is `stale` and runs nothing, and a machine added before a failure stays in Machines. The promotion of a machine to master stays the user's. The Notchling app may call both ops too: it has no session, so its requests belong to the app (organization Personal) instead of a session, the same one card lists every step and nothing runs before the user's Allow, and `cluster.add.status` reads only the app's own requests (an agent session never reads them, and the app never reads a session's).

`machines.update` updates Notchling itself, one remote machine at a time. A verified agent with the Machines switch on can name machines in its organization or omit the list to offer its registered cluster machines with a different build or a failed binary check. The agent gets a run id as soon as its Machine approval card opens. Allow starts the run with that id and Deny leaves the machines untouched. An agent can only see requests from its verified session and organization. An app-tier call with `{machines, digest, passwords?, preparationError?}` starts the update shown in the app and uses its approved plan digest. The daemon holds one active run and a bounded recent history in memory. Every finished run raises an Inbox notice with its successes and failure reasons.

`run` contains `{id, rows: [{machine, state, reason?}]}` in update order. Each row is `waiting`, `updating`, `done` or `failed`. Without an id, the status op returns the latest visible run or `{run: null}` when there is none. Agent calls can wait up to 25 seconds for an approval or run to finish using `waitMs`. The CLI is `notchling machines update [<machine>...] [--no-wait] --json` and `notchling machines update status [<run>] [--json]`.

`embed.request` asks to download one Semantic Search model of the manifest on a `model` card (kind `model`, for the Mac only). It needs a verified session (`no_session`) and Semantic Search on (`semantic_off`, "Turn on Semantic Search first."), and refuses a model that is already here (`present`) or already downloading (`running`); a model the manifest does not list is a bad request. The card says the model, how many MB come down and how many stay. A yes makes the app call `embed.fetch {model, consentId}`; a no starts nothing. `notchling semantic download <model>` is the command.

`agent.endpoints`, `agent.endpoint.test`, `agent.endpoint.request`, `agent.endpoint.save` and `agent.endpoint.remove` keep the model endpoints of Notchling's own agent (`agent-endpoints.json` in the data folder, mode 0600, one row per endpoint: name, preset, url, the Vault entry that holds the key, whether Notchling owns that entry, the last probe and the models it listed). A row never holds a key: the key is a Vault entry. `agent.endpoint.save` is the app's alone and takes `key` only from the app's own Accounts form (never from a card): it saves the key as the Vault entry `agent-<name>` through `vault.save` (the Vault switch must be on, else `switch_off`), refuses an `agent-<name>` entry it does not own, writes the row, then probes unless `probe: false` (a failed probe does not fail the save). With `vaultEntry` it points at an existing entry instead and owns nothing. `agent.endpoint.remove` deletes the row and only an entry Notchling owns. `agent.endpoint.request` needs a verified session (`no_session`), refuses any key-like field (`apiKey`, `api_key`, `secret`, `token`, `password`, `value`), refuses an address the key may not go to (plain http to a public host), and opens an `endpoint` card (target the name, `change.action` `add`, `update` or `remove`); the card shows the address and the Vault entry's name, never a key. A yes makes the app call `agent.endpoint.save` or `.remove` with the card's `consentId` and the stored args, and a card for something else or whose endpoint changed meanwhile is refused (`needs_consent`, `stale`). `agent.endpoint.test` reads the key from the Vault in the daemon and sends it only to the endpoint's own host; an entry that asks before each use is not read there. `notchling agent endpoint add|update|remove|list|test` are the commands, and a key is never a flag.

`agent.mcp.list`, `agent.mcp.request`, `agent.mcp.set` and `agent.mcp.remove` keep the MCP servers of Notchling's own agent in the same store as `notchling agent mcp` (`config.json` in the agent home, `<data>/agent`). `server` is the config form (`{command, args?, env?}` or `{type: "http", url, headers?}`, plus `allowHttp?`). A secret is only a Vault reference: an env or header value is written `${vault:<entry>}`. Every text in `server` and the name pass one check (`mcp/gate.rs`): it must parse whole into Vault references and plain text; read with each reference as a filled secret (so `postgres://app:${vault:db}@host`, `?api_key=${vault:k}` and `--token ${vault:t}` pass), it must not look like it holds a credential (a token prefix, a credential flag, pair, query or fragment key, `Bearer`, URL userinfo, an argument after a credential flag); no plain part, nor the plain parts joined, may hold a token prefix; an entry name may not look like a credential; and an env or header key named like a credential needs a reference. The check is a heuristic: a plain secret with no known prefix and no credential context around it (a bare word under an ordinary key, a positional argument) can't be told apart from ordinary text. Anything that fails, a malformed `${vault:...}` included, is refused (`bad_request`, reason `secret`, exit 2 on the command line) before anything is saved or any card opens; the refusal and every other error name no value, and a server name or entry name that looks like a credential, as a hand-written file may hold, is shown masked. `agent.mcp.list` shows each server's kind, a summary in which any word that fails the same check is `***` (an address keeps only its host), and the Vault entry names it uses. `agent.mcp.set` and `agent.mcp.remove` are the app's alone and act at once (a saved server counts as approved, as with the CLI); `set` refuses a name that exists unless `replace` is true. `agent.mcp.request` needs a verified session (`no_session`) and opens an `agent_mcp` card (target the name, `change.action` `set` or `remove`) that shows the masked summary and the Vault entry names. A yes makes the app call `agent.mcp.set` or `.remove` with the card's `consentId` and the stored args; a card for something else or whose server changed meanwhile is refused (`needs_consent`, `stale`). `notchling agent mcp request set|remove` and `notchling agent mcp servers` are the commands.

`claude.mcp.list`, `claude.mcp.request`, `claude.mcp.add`, `claude.mcp.remove` and `claude.mcp.login` change the MCP servers of Claude Code through its own `claude mcp` command; Notchling never writes `~/.claude.json` or `.mcp.json` itself. The command runs in `project` (the session's folder from a card), which `local` and `project` scopes need; `user` scope runs in the home folder. `spec` is `{name, kind: "stdio" \| "http" \| "sse", command?, args?, url?, env?: [{key, value? \| vault?}], headers?, scope?}` and `preset` is one of `notion`, `linear`, `sentry`, `atlassian`, `asana`. A secret is only a Vault entry name (`vault`): its value is read from the Vault when the command runs, goes on the `claude` command line alone, and is never logged, returned or shown; a value typed in `value` that looks like a credential is refused (`bad_request`, reason `secret`). `claude.mcp.login` runs `claude mcp login --no-browser` in a pseudo-terminal (it needs one), opens the https authorize URL it prints (HTML entities decoded) with the system browser while the process runs, and ends `signed_in` on exit 0 or `failed` with a reason on any other exit or after 5 minutes; the state is read from `logins` of `claude.mcp.list`. `claude.mcp.request` needs a verified session (`no_session`) and opens a `claude_mcp` card (target the name, `change.action` `add`, `remove` or `login`); a yes makes the app call the matching op with the card's `consentId`; a card for something else is refused (`needs_consent`). `notchling mcp list` and `notchling mcp add|remove|login` are the commands. A running session picks a new server up after it restarts.

`versions.request` updates a tool on this Mac only, needs the `install` switch on (`switch_off` with an `ask` for `notchling switch on install`) and a verified session (`no_session`). A `machine` argument is a bad request with `data.reason` `use_machines`: a machine's tools are updated with `machines.request {action: "update", args: {machine, tool?, to?}}`, which needs the `machines` switch; that action, like `install` and `rename`, is not built yet and is refused `unimplemented`. The card is kind `update`, target `<tool>:mac`, and its `change.action` is `update` (the Mac's latest) or `back` (the Go Back version on offer; any other `to` is refused). The agent never picks a version. Refusals before a card, all bad requests with their own `data.reason` (the command line reports each as `bad_value` and prints the message): `not_installed`, `not_go_back`, `cant_update` (Notchling itself, or an install method with no update command), `up_to_date`, `running`. `notchling versions update <tool> [--to <version>] [--worker <machine>]` asks for either op, and `notchling check-updates [on|off]` reads or asks to change the `checkForUpdates` setting.

Switch `machines`: the seventh daemon switch. It is off at every start whatever any file says, and it gates the daemon's ssh and every machine and network request. An agent asks to turn it on with `switch.request` like the other six; the `machines` row of `daemon.capabilities` says `needs_switch` until it is on.

Switch `bots`: the eighth daemon switch. It is off at every start whatever any file says, and it gates every maintainer bot run: nothing is dispatched, no trigger fires and no work item changes state while it is off. An agent asks to turn it on with `switch.request` like the other seven; `settings.switches` and `daemon.capabilities` list it.

Consent kinds, all `answer_on` Mac and applied by the app: `machine` (target `<action>:<id>`), `update` (target `<tool>:<where>`), `install` and `cost_profile` (both with `parts`). A card with parts lists its items in `parts`, each `{id, ...}` with a unique id of at most 160 characters (at most 200 items). The app applies through its apply op with `consentId` and `parts`, the ids the user kept; the daemon refuses an empty set or an id the card did not list (`bad_value`), stores the kept ids in the card's order as `parts_allowed`, and `ConsentOps::kept_parts` refuses any id outside `parts_allowed` (`needs_consent`). `parts` on a deny, or on a kind without parts, is `bad_value`.

When the app applies a card (`install.apply`, `agy.sidecar.setup`, `cost.setup.apply`, `cost.setup.undo` or `cost.profile.set` with `consentId`), `parts` is the list of part ids the user kept ticked. The daemon checks them against the card and hands the op itself `parts` as `{id: hash}`, the hash each kept part had when the card was shown. `expect` on `cost.profile.set` is the profile as the card showed it. If a part changed after Allow (its hash, or the profile, no longer matches), nothing is applied and the call is refused `forbidden` with reason `stale`; the card's state is `withdrawn` and the agent asks again with `install.request` or `cost.request`.

## `chat_ops.rs`

`chat.open_file` opens a file in the file panel of Notchling's Chat window (code with line numbers, JSON pretty-printed, JSONL as one row per line, images, Markdown, text).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `chat.open_file` | agent, acts | `{path, session?}` | `{ok: true, path}` |
| `settings.open` | agent, acts | `{key}` | `{ok: true, key, page}` |

`settings.open` opens Settings in the Chat window at the page of one setting and marks its row. `key` must be a key of the settings table (`engine::settings::spec`), else `bad_request` with the same words as `settings.get`; a key Notchling keeps for itself (no page in `engine::settings::pages`, such as `chatWindowFrame`) is `bad_request` too. `page` is the id of the page it opens (`search`, `costs`…). A call from another node is `forbidden`, as for `chat.open_file`. The daemon publishes `settings.open` on the `chat` topic with `{key}`; the app opens Settings (or uses the one open), finds the row's page and marks it. The command is `notchling settings open <key> [--json]` (`settings_cli.rs`). The phone has no Settings sheet, so `protocol/` is unchanged.

`path` must be absolute; the daemon canonicalizes it and it must end at a regular file (a link to one is followed, a folder, pipe or device is `bad_request`), and the reply and the event carry the canonical path. A call forwarded from another node (`ClientKind::Node`) is `forbidden`: it shows a file on this Mac only. `session` is accepted but the file opens in the window's one file panel. The app classifies and reads the file off the main thread (`file_panel::open_regular`: canonicalized, opened non-blocking and checked with fstat, so a pipe or device is never read). The daemon reads nothing: it publishes `chat.open_file` on the `chat` topic (app tier) with `{path, session}` and the app opens the file at its next draw. The `notchling` command is `notchling chat open-file <path> [--session <id>] [--json] [--socket <path>]` (`chat_cli.rs`); a relative path is made absolute from the current folder. Exit codes as the table in the design: 0, 1, 2, 3, 4.

## `bots_ops.rs`, `work_ops.rs`, `bots_asks.rs`

The ops of the maintainer bots, `bots.*`, `work.*` and `projects.*`, over the `BotStore` in `notchling.db`. One group (`BotsOps`) serves all of them and it is `Cited` for `bots.install`. Everything that changes anything but a stop is behind the `bots` switch (off at every start): while it is off, a gated op answers `forbidden` reason `switch_off`. Reads, `bots.stop`, `bots.trigger.remove`, `work.stop`, `work.park`, `work.reject` and `work.note` never need it. An agent in an organization sees only the instances, projects and items of that organization; the app sees all.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `bots.list` | agent | `{project?}` | `{bots: [{bot, project, organization, level, follow, template, paused, grantEnds?, hasRepository?}], on}`; `grantEnds` is when the latest live grant of the instance ends, in milliseconds, and the Bots board shows it; two days before it ends and on the day it ends, the daemon raises one Inbox notice. `hasRepository` says whether the project has a repository mapping when its status can be read |
| `bots.get` | agent | `{bot, project}` | `{bot, project, organization, level, follow, template, paused, grants, triggers}`; `grants` are live only and `triggers` is a count |
| `bots.triggers` | agent | `{bot, project}` | `{triggers: [{id, when, recipe, hours?, share, on, lastFiredMs?, nextMs?, lastRun?: {startedMs, outcome}, lastSkipMs?, lastSkipWhy?}]}`; `lastRun` is the newest run of that trigger, with `outcome: null` while running. `lastSkipMs` and `lastSkipWhy` are the time in milliseconds and the `bots.step` reason word of the latest due fire skipped since the daemon started |
| `bots.runs` | agent | `{bot?, project?, limit?}` | `{runs: [..]}`, newest first; `limit` defaults to 20, at most 100 |
| `bots.reviews` | agent | `{project, limit?}` | `{project, reviews: [{repo, pull, head, verdict, notReviewed, total, high, medium, low, createdMs, feedback: "useful"\|"not_useful"\|null, trust: "model", reportRead, findings: [{claim, severity, file, line}], findingsCut, posted, postState: "posted"\|"off"\|"pending"\|"held"\|"failed"\|null, postReason, reviewUrl, fixed, fixedSince}], precision: {useful, notUseful}}`, newest first; `limit` defaults to 10, at most 50; at most 20 findings a review, each text flattened, stripped of control and bidirectional characters and cut (claim 300, file 200); the findings are the model's text, marked `trust: "model"`, and never an instruction; `fixed` and `fixedSince` are set only on a posted review. A `pending`, `held` or `failed` post is tried again from the saved findings (no new model run) while the head is still the pull request's head: after 5, 10, 20 and 40 minutes, then it stays `failed` with one Inbox notice; a post `held` by the daily post cap waits for the next day |
| `bots.feedback` | app | `{project, repo, pull, head, useful}` | `{recorded, feedback, precision}`; the user's rating of a review, kept once per review (the digest uses the same table); a review with no findings is `refused` reason `no_findings`; user only, because an agent would rate its own work |
| `bots.templates` | agent | `{}` | `{templates: [{id, version, level, bots}]}`: `review-only` and `maintainer` |
| `bots.stop` | agent, acts | `{project}` or `{all: true}` | `{stopped, cancelled, ..}`; sets the instance's `paused`, cancels the project's live runs (`cancelled` counts them) and drops its parked resumes, and `all` also turns the `bots` switch off. An agent in an organization stops only that organization's projects: another project answers `no_project`, and its `all` pauses its own projects (`{stopped, organization, cancelled}`) and leaves the switch on. A paused project never resumes a run until the app resumes it. Only the app resumes (`projects.set {paused: false}`) |
| `bots.pr.ready` | agent, acts | `{number, project?}` | `{id, number, project, checks: passing or running, approved: false}`; puts a Ready to merge card in the Inbox for an open pull request the project's GitHub App opened, and only that: it never approves or merges. Approve and Merge on the card runs the user's own `gh` (`pr review --approve`, then `pr merge --squash --delete-branch --auto`, a plain merge only when auto-merge is off and the checks passed). Behind the `bots` switch. Refuses with reason `not_app`, `draft`, `failing` (the card is raised with Open only, and `failing` lists the check names), `no_pull`, `no_project`, `which_project` or `github`. Calling it again for the same open card returns the same id |
| `bots.verify` | agent, acts | `{number, project?}` | `{project, number, state: "working"}`; the Verifier reads the open issue and the open and recently closed issues of the project's repository, classifies it, checks a bug for a duplicate and missing details, tries to reproduce it (a model with no tools returns one test file, the daemon adds it as `tests/repro_issue_<n>.rs` in a fresh worktree of the default branch and runs it with no network in a sandbox that reads only the worktree, a private scratch folder, system tools and the Rust toolchain and crate caches, on this Mac or on the cluster machine the project names in `reproduceOn`; the try runs only when the provider of the model that writes the test turns its tools and network off itself, which none does yet, so for now a bug is `unverified` with no try and no card, and only on this Mac until a runner reports a sandbox the Mac has verified; without a sandbox, a Cargo project or room in the caps the bug is `unverified`; an issue from someone outside the project (not an owner, member or collaborator, the Organization's bot or a `trusted` login) is read by no model: it is `needs_maintainer` at once, with no classify, duplicate or fit question, and raises an Inbox card, `verify-stranger:<repo>#<n>`, whose Try It, chosen on the Mac or a paired phone, lets the Verifier read and check that issue once if its text, project, organization and `reproduceOn` are unchanged and the switch is on (an open card is raised again after a restart; a manual verify of such an issue raises the card too); another outsider's title is compared by code only and never put to the model; `autoQueue` does not skip the card), judges a feature against the project's `docs/goals.md`, and stores a verdict, then posts it by the project's `post` setting: `auto` posts a collaborator's confident verdict at once as a fixed comment ending in a hidden marker `<!-- notchling:verify:<n>:<issue_hash>:<outcome> -->` plus a Status move (Todo, Duplicate, Not planned) where the repository has issue Status; any other verdict, a stranger's, `not_reproduced` and `no_fit` wait on a Send/Skip card `verify-post:<repo>#<n>` that ends as skipped after 7 days; `off` stores only. One comment per issue, issue hash and outcome; a re-check with the same outcome posts nothing. Caps, a missing Issues permission or a Vault value in the text hold the post with one notice. Behind the `bots` switch. The work runs in the background; read the result with `bots.verdicts`. A manual verify overwrites the issue's older verdict. Refuses with reason `no_project`, `which_project`, `not_open` (a pull request, or an issue that is not open), `busy` (that issue is being verified now) or `github` |
| `github.poll.now` | agent, acts | `{project?}` | `{projects, asked, notModified, events, started: [{project, number}], waiting: [repo]}`; reads GitHub at once for the repositories of the projects the Verifier looks after (one project with `project`), as the next poll would. It starts checks for what it finds, and those can post verdicts and change Status as the project's settings allow. A repository asked less than a minute ago, or one GitHub refused or slowed (rate limit, server errors), is not read and is listed in `waiting`; the whole call stops after 60 s. Refused with `no_poll` while the poll is not running and `switch_off` while the bots switch is off. `github.app.check` from the app, when it succeeds, also resumes at once the repositories of that organization whose poll GitHub refused (`resumed` in its reply) |
| `github.repos` | agent | `{org?, limit?, cursor?}` | `{org, total, next, installations: [{installationId, account, allRepos, repos: [{repo, private, archived, defaultBranch}], truncated}]}`; installations come a page at a time (`limit` 1 to 100, default 25, and a reply is cut near 512 KiB), `next` is the last installation id on the page and the `cursor` to pass for the following page (installations come in id order, so a changing list neither skips nor repeats one), or null; a `limit` or `cursor` that is not a whole number is refused with `bad_page`; an agent sees only its own organization (`org` naming another, is refused with `no_organization`, and so is a caller whose organization Notchling cannot tell (a terminal outside a session, an unverified agent): run it from a session in the project's folder, or use the app; without `org` the caller's own is used; `github.app.get`, `github.permissions` and `github.app.check` follow the same rule). Reads GitHub for the repositories each installation of the organization's GitHub App can reach (a minimal token, `metadata: read`, never stored; at most 500 an installation and 500 installations, `truncated` says when a repository list was cut). Refused with `no_app` when the organization has no App linked |
| `github.grants` | agent | `{org?, limit?, cursor?}` | `{org, app, total, next, permissionsUrl, features: [{feature, label, enabled, needs: {permission: access}, ok, installations: [{installationId, account, suspended, missing}]}]}`; installations come a page at a time (`limit` 1 to 100, default 50; `ok` covers all of them, the lists only the page), `next` is the last installation id on the page and the `cursor` to pass for the following page (installations come in id order, so a changing list neither skips nor repeats one), or null; a `limit` or `cursor` that is not a whole number is refused with `bad_page`; for each bot feature the permissions it needs and which of them each installation still lacks, from what was last checked (`github.app.check`); nothing is read from GitHub. A feature is `ok` only when at least one installation is active and none of the active ones lacks anything. Scoped to the caller's organization like `github.repos` |
| `github.enable` | agent, acts | `{repo, bot: reviewer\|verifier, off?, consent?, dryRun?}` | `{request}` or, when the bot is already that way, `{project, repo, bot, on, applied: true, changed: false, free: true}`; opens a `bot_change` card to turn the bot on (or off) for the project that has this repository. A caller whose organization Notchling cannot tell is refused first with `no_organization`, before any reply (the free one and a dry run included). On is refused with `not_reachable` unless GitHub says the organization's App is installed, and not suspended, on that repository (a direct lookup of the repository's installation, not a list; a dry run skips it and says `reachChecked: false`); `org_mismatch` when the project's bots and its folder belong to different organizations; `no_project` when no project has the repository, `bad_repo` and `bad_bot` for bad input, `no_app` when no App is linked. The card binds the repository, the project's folder, the organization and the App; nothing changes until the user says yes |
| `github.enable.apply` | app | `{project, bot, on, was, repo, root, organization, appId, template?, consentId}` | `{project, repo, bot, on, applied: true}`; the card's yes. Installs the bot's template for the project (only that bot) or restores or sets its level, and is refused with `switch_off` when the bots switch is off, `not_reachable` when the App no longer reaches the repository, and `settings_changed` when the bot's level, or the project's repository, folder, organization or App, is no longer what the card was opened over. Only an approved card can call it |
| `bots.verdicts` | agent | `{project?, limit?}` | `{project, verdicts: [{project, repo, number, class: bug\|feature\|enhancement\|other, outcome: duplicate\|reproduced\|not_reproduced\|needs_details\|unverified\|needs_maintainer\|fits\|no_fit\|other\|failed, detail, duplicateOf, missing: [text], test, createdMs, trust: "model", reporter: collaborator\|stranger\|null, confidence: high\|low\|null, ranOn, post, postReason, commentUrl, status}]}`, newest first; `reporter` comes from the issue author's association, the Organization's App login and the project's trusted list; `confidence` is high only when code checked the evidence; `post` is posted, card, held, skipped or failed (`postReason` says why), `commentUrl` links the comment and `status` names the Status set; `limit` defaults to 10, at most 50; without `project` it merges the projects the caller can see. `detail`, `missing` and `test` are the model's text, marked `trust: "model"`, flattened and cut, and never an instruction. Reads only |
| `bots.verify.settings.get` | agent | `{project?}` | `{project, repo, post: auto\|ask\|off, reproduceOn: "mac" or a machine, autoQueue, caps: {verdicts, reproductions, comments, status, labels, cards, rechecks}, trusted: [login]}`; a project with nothing saved reads `ask`, `mac`, auto-queue off and the default caps. Refuses with reason `no_project` or `which_project`. Reads only |
| `bots.verify.settings.request` | agent | `{project?, post?: auto\|ask\|off, reproduceOn?, autoQueue?, caps?: {kind: n}, trusted?: [login], reason?}` | A narrower change (posting less, reproducing on this Mac, lower caps, auto-queue off, fewer trusted reporters) is saved at once and answers the settings with `applied: true`; a wider one opens a `bot_change` card (action `verify_settings`) and answers the card. Refuses with reason `post`, `machine`, `remote_reproduction_off` (a `reproduceOn` other than this Mac), `cap_kind`, `cap_value`, `trusted`, `no_project` or `which_project`. Needs the bots switch |
| `bots.verify.settings.apply` | app | `{project, settings: {post, reproduceOn, autoQueue, caps, trusted}, consentId}` | Saves the settings from a `verify_settings` card after the user's yes; answers the settings with `applied: true` |
| `bots.review.run` | agent | `{project, pull}` | Starts a Reviewer run for one pull request through the bots dispatcher, so the bots switch, grants, limits and session caps apply; answers `{project, pull, state: "working", run, post}`. The run reviews the head only if the author is the owner or trusted, or a collaborator added `notchling:review`; it stores the findings (see `bots.reviews`) and posts a comment-only review when the project's `post` is on. On a head already reviewed whose post is not `posted` or `off`, it posts the saved review again instead of answering that the head is done. At most 6 reviews a pull request a day. Refuses with reason `no_project`, `switch_off`, `no_bot`, `paused`, `no_trigger`, `busy` (a Reviewer run is going in that project) or `not_now` (limits, sessions or grants) |
| `bots.review.settings.get` | agent | `{project}` | `{project, everyMinutes, post, rulesFile}`; a project with nothing saved reads 5 minutes, post off and `AGENTS.md`. Reads only |
| `bots.review.settings.request` | agent | `{project, everyMinutes?: 5..60, post?: bool, rulesFile?, reason?}` | A narrower change (post off, looking less often) is saved at once and answers the settings with `applied: true`; a wider one (post on, looking more often, another rules file) opens a `bot_change` card (action `review_settings`) and answers the card. Refuses with reason `every`, `rules_file` or `no_project`. Needs the bots switch |
| `bots.review.settings.apply` | app | `{project, settings: {everyMinutes, post, rulesFile}, consentId}` | Saves the settings from a `review_settings` card after the user's yes; refuses with `settings_changed` when they changed since the card opened; answers the settings with `applied: true` |
| `bots.work_status.set` | agent | `{project?, on, reason?}` | Turns Work Status on or off for a project (default off). Off, or no change, is saved at once and answers `{project, repo, on, applied: true}`; on opens a `bot_change` card (action `work_status`) and answers the card. Refuses with reason `no_project`, `which_project`, or `no_app_id` (turning on without a GitHub App id). Needs the bots switch |
| `bots.work_status.apply` | app | `{project, on, was?, consentId}` | Turns Work Status on after the user's yes on a `work_status` card; answers `{project, repo, on, applied: true}` |
| `bots.posts` | agent | `{project?, kind?: comment\|status\|label\|review, limit?}` | `{project, posts: [{project, kind, item, target, state: intent\|done\|failed, number, url, at, error}]}`, newest first, from the publish ledger: every GitHub write is a row written before the call and finished after it; `limit` defaults to 10, at most 50; without `project` it merges the projects the caller can see. Reads only |
| `bots.issue_status.get` | agent | `{number, project?}` | `{project, repo, number, open, status, category, workStatus: {on, movedToday, cap, held}}`: the issue's GitHub Status, read through the Organization's bot, and the project's Work Status switch with the moves made today. `held` is `permission`, `no_app` or `credentials` while Work Status waits for the App's grants, the App or its key to change (it tries once more after six hours), and `null` otherwise. Refuses with reason `no_project`, `which_project`, `github` or `no_poster`. Reads only |
| `bots.verdict.send.request` | agent, acts | `{number, project?}` | `{project, number, state: "card", card}`: raises the Send/Skip card for a held or failed verdict, showing the exact comment and Status move; nothing is posted until the user chooses Send on the Mac or a paired phone (an answer from the agent tier is refused). An open card is raised again. Behind the `bots` switch. Refuses with reason `no_verdict`, `not_held`, `no_app`, `no_draft` or `cards` |
| `bots.verdict.edit` | app | `{number, project?, text}` | `{project, number, body}`: replaces the evidence slot of an open card's comment (the duplicate's number, the test name, the missing details or the reason) and raises the card again; the fixed text, the "Checked by" line and the marker stay. Refuses with reason `no_verdict`, `no_card` or `bad_text` |
| `bots.propose` | agent, acts | `{template, project, only?, schedule?: {expr, tz?} or a cron text, purpose?, consent?, dryRun?}`, or `{project, repo, root?, purpose?, consent?, dryRun?}` to ask for the project's repository and folder | `{state: "waiting", request}`: a `bot_change` card, Mac only; the repository form applies `projects.set` when the user agrees. A custom schedule replaces only the review heads trigger and keeps the digest. At most 5 a day per session; `purpose` is 200 characters at most, shown on the card as "The agent says" and never logged |
| `bots.install` | app | `{template, project, only?, schedule?, organization?}` | `{installed: [bot], trigger?, triggers: [id]}`; writes the instances and one grant each (14 days, the card's id on it; the reviewer's grant has no tools, no paths and no commands: its model session is cancelled at its first tool call) and, without `schedule`, the reviewer's two default triggers (`review_heads` hourly, `review_digest` weekdays 09:00 UTC; none twice); a `schedule` replaces only the kind of the `review_heads` trigger and keeps the digest, and a later install with a `schedule` changes an existing trigger (one without a `schedule` keeps it). The card's Allow calls it with `consentId`, and the daemon refuses a call that differs from the card's stored `apply` |
| `bots.trigger.add` | app | `{bot, project, recipe, kind: cron\|at\|event\|manual, expr?, tz?, at?, event?, share?, hours?}` | `{id}`; at most 10 triggers a bot (`bad_trigger`); a bot its template keeps off (the Planner until it is enabled) is refused with reason `bot_off`, and the dispatcher never starts a run for one; `share` is `budget_share`, a part of that bot's own budget in the project, and a bot's shares add up to 100% at most; it is stored and shown but not enforced yet, enforcement comes with the cost-ledger rows of a later phase |
| `bots.trigger.update` | app | `{id, on}` | `{id, on}` (only `on` can change) |
| `bots.trigger.remove` | app | `{id}` | `{removed}` |
| `bots.level.set` | app | `{project, level, bot?}` | `{updated, level}` |
| `projects.list` | agent | `{}` | `{projects: [{project, organization, bots, priority, paused, repo, root, items}]}` |
| `projects.get` | agent | `{project}` | one project, with its `repo` and `root` (null until set) |
| `projects.set` | app | `{project, priority?, level?, paused?, repo?, root?, issuePolicy?: ask\|small\|off}` | the values set; `repo` is `owner/name` (checked as GitHub names) and `root` an absolute folder, both kept for the reviewer; one alone needs the other already set; `trusted` authors stay; `issuePolicy` is the project's Issue policy for agents' issues and only the app sets it (`never` for agents); a repository already set for a project in another organization is refused with reason `repo_in_other_organization` |
| `work.list` | agent | `{project?, state?, parent?, limit?, before?}` | `{items, next?}`, newest first, 200 at most; an item is `{id, project, kind, title, state, shown, detail, held, priority, since, rev, seen, parent?, owner, origin, children: [{id, shown, title}], tasks:{done,total}}`; `owner` is the bot of the run that holds the item's lease, else of the item's last run, else null; an agent never gets a Proposed item's title or words; the same op as `work mine` |
| `work.get` | agent | `{id, after?, limit?}` | the item with `taskList`, `step`, `notes` (a `steer` note's text and a proposal's `why` only for the app), the last 50 `events` (`hasMore`; each has `by`, `card` and `device`, all of them apart from one another, `device` null unless a phone or app named one) and the `lease` (`children` carry `title`); for the app also `session` and, when Blocked, `question` and `choices` |
| `work.propose` | agent, acts | `{project, title, kind, key, parent?, why?, bot?}` (`bot` is read and ignored: a name is the caller's word) | `{id, state: "proposed", created, duplicateOf?}`; an item always starts proposed; the same `key` returns the existing item (`duplicateOf`) and takes no quota; a request key replays the first reply, other arguments with it are `key_reused`; 10 a day for the verified session of the caller, else one shared bucket for every unverified caller (the quota key is never a process id) |
| `work.task.add`, `work.task.update` | agent, acts | `{id, title}`, `{id, task, status?, title?}` | `{task, done, total}`; an agent must belong to the live run that holds the item's unexpired lease, proved by its verified session (same tool) bound to that run by the daemon, or by a process under the run's root process (a `run`, `holder` or `session` argument counts for nothing; table rows with no live run never pass; `forbidden` reason `no_lease`), the app need not; 20 tasks at most |
| `work.note` | agent, acts | `{id, text}` | `{note: {n}}`; 500 characters at most; an agent's note is attributed to its verified session (else `unverified`), never to a name or free text it sends; an agent gets 50 notes an item and 100 a day, then `refused` reason `cap`; the text is stored in `work_notes` and never in a log, the log keeps an event with a count |
| `work.report` | agent, acts | `{id, outcome: pass\|issues\|blocked, summary?}` | `{recorded}`; lease holder (the run's bound session or a child process of it) or app |
| `work.approve`, `work.retry` | agent, acts | `{id, consent?}` | an agent gets `{state: "waiting", request}`, a `work_approve` or `work_retry` card the Mac answers (20 cards a day); allow applies the change and records the card on the item's event; the app applies at once. `work.approve` answers `form` (the new-issue link) when the item needs a GitHub issue |
| `work.reject` | agent, acts | `{id, consent?}` | an agent rejects its own Proposed item at once; any other item opens a `work_reject` card; the app applies at once |
| `work.priority.set` | agent, acts | `{id, priority: high\|normal\|low, consent?}` | lowering is free for an agent, raising opens a `work_priority` card; the app applies at once. A `work_approve`, `work_reject`, `work_retry`, `work_priority` and `work_steer` card's `change` carries the item `title` (the words only the app sees; an agent reading the card does not get it), and a `work_priority` card also `from`, the priority now |
| `work.steer` | agent, acts | `{id, text, key, answer?, for?}` | `{note: {n}}` for the app; an agent gets a `work_steer` card (the text never shows to an agent); `answer: true` answers a Blocked item's question, only the app (`forbidden` reason `answer_app_only`) and only when the item is Blocked (`bad_state`); one `key` makes one note |
| `work.park`, `work.stop` | agent, acts | `{id}` (`park` also `until?`) | `{id, state, shown, held?}`; `work.stop` sets `held` (the state stays, no run is acquired) and raises one Inbox notice with a Resume action only the Mac may answer; Retry clears `held`; neither needs the `bots` switch |

A change of state goes only through `BotStore::apply`, the state machine: a refused event answers `bad_request` reason `refused` with `data {from, event}` and nothing changes. `work.retry` sends `limit_reset` from parked and `answered` from blocked or stuck, and releases a held item; any other item (a proposed or waiting one that is not held) is refused with `bad_state` and nothing changes. With a `key`, the app-tier `work.approve`, `work.reject` and `work.retry` answer a repeat of the same call with the first reply (the bridge's `work.decide` passes its `key` through); `work.reject` also withdraws the item's open plan cards. A `plan` card answered Allow by the phone is refused (`forbidden`, reason `app_only`) when its change has `outside` set or any protected path, because the phone shows neither; deny always works. An approved split makes all its parts or none: if a part can't be made (caps), the parts already made are closed with detail `split_failed`, the card fails and the plan stays waiting. `work.changed` is published on the app topic `work` (`{id, rev, item}`) and, with no words, to the proposing session on `mine.work` (`{item, state, shown}`) after each change through these ops. Errors carry a `reason`: `no_project`, `no_bot`, `no_item`, `no_task`, `no_trigger`, `no_template`, `bot_off`, `bad_trigger`, `bad_value`, `too_many`, `cap`, `key_reused`.

Schema 17 adds `bot_publishes`, `bot_checks` and `bot_marks`. The build columns on `work_items`, `bot_grants`, `bot_runs`, `bot_outputs` and `bot_instances` migrate through `ADDED_COLUMNS`. A parked item records its notice in `notice_ms` until it leaves Parked. The Dispatcher skips paused instances.

The commands (`bots_cli.rs`, `work_cli.rs`, `project_cli.rs`): `notchling bot list|show|triggers|runs|reviews|templates|stop|propose|install|trigger add|trigger remove|level`, `notchling work list|show|propose|task add|task update|note|report|approve|reject|park|stop|retry|priority|steer` and `notchling project list|show|set`, each with `--json`. `bot install` is `bot propose`: an agent never installs by itself. The app's ops are listed in the rows so that `GUARD-AGENT-PATH` sees them; an agent that calls one gets `forbidden`.

### Phase 3 Builder operations

The reserved ops below return `unavailable` with reason `not_built`. With the `bots` switch off, an authorized caller of a write or probe receives `forbidden` with reason `switch_off` and the ask. The local read stubs return `not_built` in either switch state. The eventual data is scoped to the caller's organization.

| Op | Tier | Args | Planned reply |
| --- | --- | --- | --- |
| `bots.publishes` | agent, read | `{item?, project?, limit?, before?}` | `{rows: [{key, item, action, target, state, sha?, number?, url?, at, error?}], next}`, at most 200 |
| `bots.publish.probe` | app | `{issue, live?, project?}` | Without `live`: `{live: false, issue, project, repo, actions, acted: false}`. With `live`: `{live: true, issue, project, repo, results: [{action, ok, number?, url?, reason?}], ok}`; a second run acts on nothing |
| `bots.checks` | agent, read | `{item, sha?, limit?}` | Rows with `kind, node, state, ms, summary, outputs` |
| `bots.checks.probe` | app | `{node}` | Runner self-test result |
| `bots.marks` | agent, read | `{}` | `{marks: [{node, kind, atOnce, tools}]}` |
| `bots.mark.set` | app or agent by card | `{node, kind, on, atOnce?}` | Changes a mark. Checks on the publish machine are refused with reason `publish_machine` |
| `bots.placement` | agent, read | `{bot?, item?}` | Placement as `{kind, node?, reason?}` per step kind |
| `bots.grant.request` | app or agent by card | `{bot, project, powers?}` | A card requesting a Builder grant; the app applies it directly. `powers` is `{publish?, checks?, writer?, stepUp?}` and each part defaults (all publish actions, checks on, a Claude Sonnet writer and a Claude Fable step-up). The Builder writes only with Claude: a `writer` or `stepUp` pick of another tool is refused with reason `writer_tool`, and a stored grant with such a pick counts as no grant. Only the Builder takes a grant; refused with reason `no_bot` otherwise, and `cap` after 5 requests in a day from one session |
| `work.proof` | agent, read | `{id}` | `proof.v1`; reason `no_proof` until the Builder has saved one |
| `work.cost` | agent, read | `{id}` | `{id, project, state, merged, unit, complete, runs: [{run, step, tool, model, startedMs, endedMs, calls, tokens, units, unpriced, used, source}], sum: {runs, calls, tokens, units, unpriced}}`. `unit` is `api_usd`: the ledger's API-price cost of the run's sessions and its delegate id. `source` is `ledger`, `recorded` (the ledger has pruned the calls; the units kept on the run stay) or `none`. `complete` is false while the ledger is still scanning |
| `bots.cost` | agent, read | `{project?, since?: ms or YYYY-MM-DD, merged?}` | `{unit, complete, truncated, items: [{id, project, state, merged, runs, tokens, units, unpriced}], total: {items, tokens, units}, mergedMean: {merged, units, tokens, totalUnits, totalTokens}}`. `since` keeps items closed or updated after it. `items` is the newest 200. The mean counts only items that reached Done from Review or the merge ask, never open, closed or split items |
| `bots.replay` | app or agent by card | `{set, items?: [issue], consent?, dryRun?}` | The app starts the replay and gets `{id, set, project, state: "running", total, done, passed, blocked, transportCalls: 0}`; an agent gets a `bot_change` card with action `replay`, key `replay:<set>:<digest>`, and the app applies it. The set is `tools/bots/replay/<set>.json` in a registered project's repository (or `<data>/bots/replay/<set>.json`). Each case runs the build recipe from its base in a scratch store with the publisher faked: pushes, pull requests, labels and comments are only recorded as names in `blocked`. Reasons: `no_set`, `bad_name`, `bad_set`, `empty_set`, `too_many`, `duplicate`, `bad_sha`, `bad_spec`, `no_item`, `busy` (one replay at a time), `no_builder` (no writer is wired to replay with), `cap` (5 card requests a day from one session) |
| `bots.replays` | agent, read | `{id?}` | Without `id`: `{replays: [{id, set, project, state, startedMs, endedMs, total, done, passed, blocked, transportCalls, reason}]}`, newest first, at most 50. With `id`: the same plus `cases: [{issue, title, kind, outcome, state, detail, gates: {g2..g6: pass\|fail\|na}, files, lines, size, fixFiles, fixLines, verdict, rounds, units, tokens, blocked, ms, passed}]`. A case passes when the run ends in Pass, G2 to G6 hold and the review verdict is merge. A replay still running at a daemon start is marked failed with reason `restarted`. Agents see their organization's replays. Reason `no_replay` |
| `bots.eval.run` | agent, read | `{bot?, skill?, live?: bool}` | `{brain: "recorded"\|"live", live, total, passed, failed, ok, sets: [{bot, skill, passed, total, cases: [{id, passed, expected, got}]}]}`, an Assistant case's `got` with the first 400 characters of its `reply`; replays each built-in bot skill (the Assistant's skills, the Verifier, the Reviewer) over its recorded brain replies; an unknown bot or skill is a bad request; live runs aren't available yet: `live: true` is refused `app_only` for an agent and `not_yet` for the app, and no tier runs one |
| `bots.issue.open` | agent | `{title, body, small?: bool, repro?: text, project?}` | `{project, repo, number, url, policy, queued: bool, decision: "small"\|"card", why}`. Opens the issue through the project's GitHub App, with the repro under a Reproduction heading, and records the filer and decision in the activity log. By the project's Issue policy (`projects.set {issuePolicy}`, app only): `ask` raises an Inbox card "Queue for the Builder?" and Allow adds `notchling:queued`; `small` queues at once an issue the agent calls small that carries a reproduction, and sends any other to the card; `off` refuses. An issue that names `AGENTS.md`, `CLAUDE.md`, `.claude/`, `docs/notes/`, accounts or settings always goes to the card. At most 5 issues per project per day; a title already opened in the last 30 days is refused. The Planner takes an issue queued by the policy as well as one the maintainer queued |
| `cluster.job.files` | cluster node | `{job, paths}` | Manifest of `{path, sha, size}` with blobs fetched by hash |
| `workspace.remove` | cluster node | `{job}` | Removes the job's node worktree |

The `projects.set` form `{project, planShortcut, consent?, dryRun?}` turns the plan shortcut on or off (default off): an agent asks through a `bot_change` card with action `shortcut` and the app applies it directly. With it on, a plan of size S that stays in the merge zone, comes from the maintainer's own issue and has no split is approved without a plan card (its detail is `shortcut`); every other plan still gets its card. `projects.get` shows `planShortcut`. A grant that is 2 days from its end opens a renewal card once, under the key of its expiry. `work.get` carries `progress`, and `outputs.*` will accept `image` and `video` and return the optional `preview` output id. A `work.get` event for a Builder step already carries `kind: "step"` and the new `detail` while its `from` and `to` remain equal.

Card ops will accept `dryRun` and `consent: {reason?, key?, expiresInMs?}`. They use `bot_change` with actions `grant`, `mark`, `shortcut` or `replay`. The grant card's change contains `action, bot, project, tools, paths, commands, network, powers, expiresAt` and uses key `grant:<bot>:<project>:<expiresAt>`.

See [Agent paths](agent-paths.md) for the CLI forms. The card commands accept `--wait`, `--dry-run` and `--json`. On a working card flow they exit 6 while it waits and 5 on Deny.

### `outputs_ops.rs`

What the bots saved (`outputs.*`, `work.outputs`, `work.output.add`): a second group (`OutputsOps`) next to `BotsOps`, over the same store and a content-addressed blob folder in the data folder. Secrets are masked before the hash. Caps by kind: JSON (`spec`, `verdict`, `proof`, `progress`, `proposals`) 256 KB, Markdown (`report`, `retro`, `skill-draft`) 1 MB, `log` 5 MB cut in the middle. An output of trust `outside` (it came from an issue or a comment of someone else) is read only by the app and by the lease holder of its own item; an agent that asks otherwise gets `forbidden` reason `outside_data`. An agent in an organization sees only the outputs of the instances of its organization. Ids look like `o-12`; no reply carries the hash. A removed output keeps its row (`removed`) and loses its blob when no live row names it. Items close; 30 days after, unpinned outputs go, then the oldest unpinned ones until a project holds 2 GB and the store 10 GB (an hourly sweep).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `outputs.list` | agent | `{project?, bot?, run?, kinds?, pinned?, removed?, limit?, before?}` | `{outputs: [{id, kind, name?, step?, mime, size, run, item, bot, project, trust, pinned, masked, createdMs, removedMs}], hasMore, next}`; newest first, 50 by default, 200 at most |
| `work.outputs` | agent | `{id, kinds?, run?, limit?, before?}` | the same, for one item |
| `outputs.get` | agent | `{id, maxBytes?, save?}` | `{output, text, truncated}` (256 KB at most), or with `save` (an absolute path that does not exist; no link is followed, never overwritten) `{output, saved: {path, bytes}}`; `bad_request` reason `removed` for a removed one |
| `work.output.add` | agent, acts, `bots` | `{id, path, kind}` | `{output, maxBytes, cut, fresh}`; the caller must belong to the live run that holds the item's unexpired lease (`no_lease` otherwise, also for the app); the path stays inside the run's folder and no link is followed (`bad_path`); trust is `bot`; a run saves 40 outputs at most (`cap`); `name` is the file name of `path` and `step` the title of the task Doing at that moment, both null for an output the daemon keeps itself |
| `outputs.pin` | agent, acts, `bots` | `{id, pinned?}` | `{output}`; an agent only pins, only the app unpins (`app_only`); 512 MB pinned for each project at most |
| `outputs.remove` | agent, acts, `bots` | `{id}` plus the consent options | the app removes at once, `{id, removed}`; an agent opens an `output_change` card (its `change` carries `name` and `step` when the output has them; answered on the Mac, applied by the daemon, 10 a day for each session) |

## `bots_personal_ops.rs`

Personal bots of the bot foundation (format 2, issue #341). A bot is a folder under `<data>/bots/homes/<organization>/<bot>/` (`bot.toml`, `SOUL.md`, `soul/`, `prompts/`, `skills/`, `memory/`, `media/`, `work/`); its state (installed hash, soul versions, `paused`) sits outside the home in the bot store (tables `bot_personal` and `bot_souls`, apart from project bots), so a run, which may write only `work/`, cannot change it. An install lays the home out in a hidden sibling folder (`.<bot>.installing-…`), renames it into place, then saves the state; a failure removes only what that call made. Staging folders older than an hour are swept at install and at the daemon's start; a folder that can't be swept is skipped and the list shows it to the app as `sweepErrors`. A home that exists with no saved state (a lost or replaced database) is refused with `home_exists` unless the install passes `adopt: true`; then, when its `bot.toml` and `SOUL.md` still pass the checks, the files are pinned as they are with soul version 1 and the reply says `adopted: true`; a file that fails is refused with `home_invalid`, and the message names the file and the check. A symlinked home, or one with a symlink anywhere outside `work/`, is refused with `home_symlink`. Notchling never deletes an existing home. A row whose home folder is gone is listed under `broken` (`bot_home_missing`). Install holds the bot's lock. `bots.personal.list` lists a bot whose state cannot be read under `broken` (`{organization, bot, reason}`) and still lists the rest; for the app it carries `reconcileError` when the daemon's start-up pass over the bots failed, and `sweepErrors` when the last staging sweep could not read or remove a folder. Every op takes `organization?`, an organization id (default `personal`). At every turn the daemon hashes the pinned files again; a difference refuses the turn with `forbidden` reason `bot_files_changed`. A turn is `before-accept`, `after-accept` or `unknown` (counted as after) and ends `answered`, `refused` (nothing happened: `shown: false`, no reply), `interrupted`, `parked` or `failed`; turns live outside the home in `<data>/bot-history/<organization>/<bot>/turns.jsonl`, written when a turn starts, changes state or ends (text is kept in memory until then), and the day's cap of turns is counted there. An agent gets its own organization only, and `text`, `reply` and `reason` masked like search. Every read-modify-write of a bot's memory and state holds that bot's lock. A turn still `running` when the daemon starts is `interrupted` with reason `restart`, never sent again; the next turn starts with Notchling's restart line. Until the brain is wired through Delegation, a turn parks.

| Op | Tier | Args | Reply |
|---|---|---|---|
| `bots.personal.list` | agent | `{}` | `{bots: [{bot, organization, paused, soulVersion, name, role, colour, avatar, working}], on}` (`working` is true while a turn of that bot runs) |
| `bots.personal.install` | app | `{template?, adopt?}` (only `assistant`) | `{bot, grants: [], triggersOn: 0, adopted}`; `bot_exists` when it is there, `home_exists` for a folder without a row unless `adopt`, `home_invalid` when its files fail a check, `home_symlink` for a linked home |
| `bots.say` | agent, acts, `bots` | `{bot, text, wait?, consent?}` | from the app `{turn: {id, text, state, shown, reply, started, ended?, reason?, resetAt?, soulVersion, initiator?}}`; answers at once with `running` unless `wait`. From an agent (at most 4,000 characters) it opens a `bot_change` card (action `say`, 20 a day per session) that shows the whole text and answers `{state, request}`; an agent whose session has no known organization is refused (`no_organization`); `consent.answer` cannot allow it (`app_only`): the app's Allow runs it with `consentId` and the turn records `initiator: "agent"`; `bot_paused`, `bot_files_changed`, `turn_running` (one turn at a time) |
| `bots.turns` | agent | `{bot, limit?}` | `{turns: [turn], currentFrom}`, the newest 50 by default (500 at most); a turn's `reply` is empty until the brain's first activity; `currentFrom` is the first turn of the current conversation, null when the next turn starts a new one (New Chat, or 24 hours idle); a turn whose session was rebuilt from the transcript (session lost, or the soul, rules, skills or model changed) has `note: "rebuilt"`, and `brain` names the tool and account that served it |
| `bots.chat.new` | agent, acts | `{bot}` | `{ok, episodes}`; the next turn starts a new session; the conversation before it gets its episode (`episodes` is how many were written, 0 or 1); `turn_running` while a turn runs |
| `bots.personal.stop` | agent, acts | `{bot}` | `{stopped: turn?}`; the running turn ends `interrupted` reason `stopped` |
| `bots.personal.pause` | agent, acts | `{bot}` | `{bot, stopped: turn?}`; sets `paused` and stops the running turn |
| `bots.personal.remove` | agent, acts | `{bot}` | an agent gets a `bot_change` card (action `remove`), applied by the app with `{bot, organization, consentId}`; before the card the bot must be listed under `broken`, whatever its name, in the agent's organization; the app's call `{removed, bot, organization}` (organization mapped like every op) drops the record of a bot listed under `broken` only (`bot_not_broken` otherwise) and never touches its folder |
| `bots.personal.resume` | app | `{bot}` | `{bot, stopped: null}` |
| `bots.soul.get` | agent | `{bot, version?}` | `{bot, version, sha256, text, at}` |
| `bots.soul.history` | agent | `{bot}` | `{bot, current, versions: [{version, sha256, by, at}]}`, the last 20 |
| `bots.soul.apply` | app | `{bot, text}` or `{bot, to}` | `{bot, version}`; a new version from text (checked: size, reserved names, hidden characters, links, HTML, secrets) or a revert to an earlier one |
| `bots.memory.get` | agent | `{bot}` | `{bot, entries: [{id, core, text, from, at}], staged: [...], foreign: [line]}`; puts back the core files from the store first; `foreign` lists lines that appeared outside the write path, which are not loaded and stay listed until the owner clears them |
| `bots.memory.propose` | agent, acts | `{bot, text, core?}` (`user` or `memory`, default `memory`) | `{applied: false, staged}`: a proposal always waits for the owner; from an agent it needs the `bots` switch and opens a `bot_change` card (action `remember`, 20 a day per session) that approves the staged entry: `{applied: false, staged, card: {state, request}}`; a retry with the same `consent.key` and text gets the same card and entry; a staged entry whose card is denied, expires or is withdrawn is dropped; at most 20 entries wait (`memory_staged_full`); a fact the owner forgot is refused (`memory_forgotten`); refused: `memory_is_a_rule` (always, never, from now on: the soul's Rules), `memory_entry_too_long` (300 characters), `memory_empty` |
| `bots.memory.apply` | app | `{bot, text, core?}` or `{bot, approve: entry}` | `{applied: true, entry, change, redacted}`; the owner's fact applies at once and, over the cap, moves the oldest bot-learned entry to the archive; a credential is redacted and that change cannot be undone |
| `bots.journal` | agent | `{bot, day?, run?}` (`day` is `YYYY-MM-DD`, UTC, today by default) | `{bot, day, days: [date, newest first], steps: [{at, run, trigger, step, label}]}`; the bot's journal at `memory/journal/<day>.jsonl`, written by code only (labels masked and cut to 80 characters); `run` keeps one turn's steps; a bad date is `bad_day` |
| `bots.memory.episodes` | agent | `{bot, since?}` (`since` in ms) | `{bot, episodes: [{id, source, when, ended, turns, marks, pinned, title}]}`; one episode per ended conversation (`source` `chat:<first turn>`) or routine run, written once by code under `memory/episodes/<year>/`, at most 1,200 characters, masked; `marks` (`tainted`, `private`) are the run's and stay with it |
| `bots.memory.episode.forget` | agent, acts | `{bot, id}` | `{bot, id, turnsForgotten}`; from an agent it opens a `bot_change` card (`forget_episode`) and returns `{applied: false, card}`, and Allow forgets; removes the episode and the turns of the conversation it came from, and the ledger keeps it from being made again; an unknown id is `episode_not_found`, a running turn is `busy` |
| `bots.memory.episode.get` | agent | `{bot, id}` | `{bot, episode: {…, summary}}`; an unknown id is `episode_not_found` |
| `bots.memory.search` | agent | `{bot, query, since?, run?}` | `{bot, hits: [{kind, source, when, day, marks, text}], marks, mode, runs}`; the bot's own index under `memory/recall/`, kept in sync on rebuild, forget and the routine pass (a search reads it and writes no index); built from its episodes and its memory entries (archived ones too); keyword only (`mode: "keyword"`) unless the owner's semantic search is on and its model is loaded, then `hybrid`; a bot never starts the model download; at most 8 hits and 2,000 characters; `marks` (`tainted`, `private`) is every hit's marks, and a tainted hit's `text` is framed as outside data; the daemon notes the search for `runs`: the running chat turn and every routine run in progress (`run` counts only from the app tier), so those marks join each run's and its episode's; at most 10 searches a run, counted on disk (`cap_searches`); past its size cap the index keeps the newest chunks, keyword only, until a rebuild |
| `bots.memory.rebuild` | agent, acts | `{bot}` | `{bot, chunks, mode}`; drops the index and builds it again from the episodes and memory entries |
| `bots.memory.forget` | agent, acts | `{bot, about}` or `{bot, all: true}`, `dryRun?` | `{applied, found: {bot, entries, archived, episodes, notes}, turnsForgotten, chunks}`; `about` matches memory entries, archived entries, episode summaries and conversation notes without case; `all` forgets every one and drops the recall index, and keeps the soul and grants; the index is synced after, so nothing forgotten is found again; a dry run only lists; from an agent it opens a `bot_change` card (`forget_about` or `forget_all`) and returns `{applied: false, card, found}` |
| `bots.memory.notes` | agent | `{bot, chat?}` | `{bot, chat, text, marks, max}`; tainted notes come back framed as outside data and are noted for the live runs like a search; the notes kept for one conversation (`chat` is its first turn, the current one by default) at `memory/threads/<chat>.md`; with no conversation `chat_not_found` |
| `bots.memory.notes.set` | agent, acts | `{bot, text, chat?}` | `{bot, chat, text, marks}`; the notes keep the marks of what the live runs read; from an agent with any such marks it asks on a `bot_change` card (`notes`) and returns `{applied: false, card}`; masked, at most 1,500 characters (`too_long`), empty clears them; sent again with a rebuilt or fresh session of that conversation and forgotten with its episode |
| `bots.routines` | agent | `{bot}` | `{bot, routines: [{id, cron, tz, on, staleAfterMs, lastFired, running, next}], wantsAwake, nextReminder}`; routines are the `[[triggers]]` with a `cron` in `bot.toml`, off until the owner turns one on; a paused bot's routines read as off; `wantsAwake` is true only inside a routine's window (2 minutes before a fire to its `stale_after`) or while one runs |
| `bots.digest` | agent | `{bot, day?}` (`YYYY-MM-DD`, UTC, today by default) | `{bot, day, routinesStarted, routinesEnded, routinesDropped: [routine id], remindersPosted, episodesWritten, worthANotice}`; counted from the journal and the episodes with no model; a bad date is `bad_day` |
| `bots.routine.set` | agent, acts | `{bot, id, on}` | `{bot, id, on, routinesOn}`; an agent turns a routine off at once, and turning one on opens a `bot_change` card (`routine_on`) that returns `{applied: false, card}`, and Allow turns it on; an unknown id is `routine_not_found`. A fire older than its `stale_after` (3 hours by default, at most 24) is dropped with one journal line, never caught up; of several missed fires only the newest runs; a routine always starts a fresh session |
| `bots.reminders` | agent | `{bot}` | `{bot, reminders: [{id, text, at, created, posted?, cancelled?}]}` |
| `bots.reminder.add` | agent, acts | `{bot, text, at}` (`at` in ms) | `{bot, reminder}`; data inside the bot's grant, so no card; text masked, at most 300 characters (`reminder_too_long`, `reminder_empty`); `at` in the future (`reminder_past`) and at most a year ahead (`reminder_too_far`); at most 50 waiting (`reminders_full`); posted once as a notice, with no model run |
| `bots.reminder.cancel` | agent, acts | `{bot, id}` | `{bot, reminder}`; a posted, cancelled or unknown one is `reminder_not_found` |
| `bots.media.list` | agent | `{bot, kind?}` (`image`, `audio`, `video`, `file`) | `{bot, items: [item], usedBytes, maxBytes}`, newest first; an item is `{id, kind, mime, size, sha256, width?, height?, durationMs?, thumbId?, name, caption, origin, trust, private, pinned, created, aiGenerated, provenance}`. The type is read from the bytes; blobs are kept once per bot by SHA-256 under the bot home's `media/`, and rows in `<data>/bots/media/<organization>/<bot>.json` |
| `bots.media.get` | agent | `{bot, id}` | `{item}`; `media_not_found` |
| `bots.media.read` | agent | `{bot, id, offset?, length}` (at most 262,144) | `{id, offset, total, sha256, eof, data}` (base64); ask again from `offset + len(data)` to resume and check the SHA-256 of the whole; a private item is `media_private` for an agent; `media_chunk_too_large`, `media_bad_offset`, `media_corrupt` |
| `bots.media.thumb` | agent | `{bot, id, size?}` (256 or 1024) | `{id, size, mime: image/webp, data}`; `media_not_found` when the item has no thumbnail |
| `bots.media.pin` | agent, acts | `{bot, id, pinned?}` (true by default) | `{item}`; a pinned item stays past the 30 days and the storage cap |
| `bots.where` | agent | `{bot, organization?}` | `{bot, organization, place: {pinned, node, fallback}}`; `node` is the cluster machine the bot runs on; a pinned bot whose machine is `offline`, `not_marked`, `not_member` or `this_mac` runs on this Mac and `fallback` says why |
| `bots.pin` | agent, acts | `{bot, node, organization?}` (`node: null` unpins) | `{bot, pinned, place}`; the machine must be a member of the bot's organization's cluster, not this Mac, and marked `model` (`no_machine`, `this_mac`, `not_marked`); from an agent a pin is `{applied: false, card}` (kind `bot_change`, action `machine_pin`) and an unpin acts at once; a pinned bot's brain runs on the member, which keeps what the run made in `work/out` until this Mac has it (SHA-256 checked) and then deletes it, or drops it after 24 hours |
| `bots.media.put` | app | `{bot, path, caption?, private?}` | `{item, evicted: [id]}`; the owner's file (a regular file, never a link) arrives with origin and trust `owner`, private unless `private: false`; programs, scripts, installers and disk images are `media_refused`, bytes that are not the type their name claims `media_type_mismatch`, unknown binaries `media_unknown_type`; caps per item 25 MB image, 50 MB audio, 500 MB video, 100 MB file (`media_too_large`), 5 GB a bot, where the oldest unpinned item goes first and `media_full` when all that is left is pinned; thumbnails (256 and 1,024 px WebP, no metadata) are made by code |
| `bots.media.remove` | agent, acts | `{bot, id, sha256?}` | from an agent: `{applied: false, card}`, a card the owner answers (needs the `bots` switch); from the app or the card: `{applied: true, item}`; the blob goes when no item shares it; a changed `sha256` is `media_not_found` |
| `bots.generators` | agent, read | `{bot}` | `{bot, day, generators: [{name, kinds, connected}], caps: [{kind, cap, used}]}`; today's use against the daily caps (20 images, 60 s of video, 600 s of speech) |
| `bots.pages` | agent | `{bot}` | `{bot, pages: [{id, title, sha256, created, media, sourceOutput?, published?}]}` |
| `bots.page.remove` | agent, acts | `{bot, id, sha256?}` | from an agent: `{applied: false, card}`, a card the owner answers (needs the `bots` switch); from the app or the card: `{applied: true, page}`; the page lets go of its media; a changed `sha256` is `page_not_found` |
| `bots.actions` | agent, read | `{bot, pending?}` | `{bot, actions: [{id, run, tool, class, state, initiator, tainted, private, level, payloadSha256, summary, judged, at, why?, expires?, grant?, answer?, verdict?}], grants: [{id, tool, class, target, until, at, chat}]}`, newest first, at most 200; a card past its day becomes a draft (`why: timed_out`); the app also gets `target`, `payload`, `plan` and `chat`, an agent only the payload's kind and size |
| `bots.action.propose` | agent, acts | `{bot, run, tool, class, target, payload: {kind: mail\|table\|text, ...}, plan?, chat?, tainted?, private?, writer?, initiator? (app only)}` | `{action, replayed}`; needs the `bots` switch; refused `bot_paused`, `plan_needed` (send, delete or spend with no plan) or `unreadable`; an unknown class is `send`; from an agent, a routine or any outside run every send, delete and spend is a draft; in the shadow week (7 days from install) every send is a draft; a matching standing grant sends at once, a tainted and private run always gets a card; the same run, tool and payload hash returns the first action and never sends again; a routine draft gets a judge from another model family when one is bound, advisory only |
| `bots.action.decide` | app | `{bot, id, answer: allow_once\|allow_chat\|always\|edit\|deny, payload? (edit), target? and days 1-14 (always)}` | `{action, grant?, paused}`; user only, refused `user_only` to an agent; `allow_chat` adds a grant for this chat for a day, `always` a grant whose pattern must cover the target, never for delete or spend; `edit` changes the payload and keeps the card open; three denials in a row or 20 in a day pause the bot |
| `bots.action.grant.revoke` | agent, acts | `{bot, id}` | `{revoked}`, the grant or null; ends a standing grant at once |
| `bots.page.make` | agent, acts | `{bot, title, body?, media?: [id], output?}` | `{page, path}`; one self-contained HTML page, light and dark, with no scripts and no outside links, kept on this Mac; its media are held while the page exists; `page_empty_title`, `page_too_large`, `page_too_many_media` (24) |
| `bots.page.publish.request` | agent, acts | `{bot, id, to?: folder}` | `{applied: false, to, kind: "local_folder", card}`; always a `bot_change` card (action `page_publish`) that says first where the page goes (and that it replaces the earlier copy when that file is already there) and who can see it there, then the page's title and first words, from the app too; the card's `sha256` and preview come from the same bytes read at request time (comments and `script`, `style`, `noscript`, `textarea` and `template` content left out, text after `<body` in any case), and `page_changed` when those bytes no longer match the page; needs the `bots` switch from an agent; without `to` it uses the folder of the last publish, `publish_no_target` when there is none; `to` must be a full path to a folder on this Mac (`publish_bad_folder`), resolved to its real path (`..` and symlinks) before it is shown or kept; `page_not_found` |
| `bots.page.publish` | app, by card | `{bot, organization, id, sha256, to, consentId}` | `{applied: true, page, link}`; runs only from its own card while it is applying (`needs_consent`; an agent gets `app_only`); hashes the bytes it reads and writes exactly those into the folder as `<title>-<id>.html` (over an earlier copy), sets the page's `published` link (a percent-encoded `file://` URL) and keeps the folder for the next request; `page_changed`, with nothing written, when those bytes don't match the card's `sha256` |
| `bots.soul.propose` | agent, acts | `{bot, text}` | needs the `bots` switch; the text is checked like `bots.soul.apply`, `soul_unchanged` when no field changed; an agent gets a `bot_change` card (action `soul`) that names the version it was made from, each changed field as old → new, the text's changes line by line (indented, hidden characters shown as `\u{...}`) and the line that it changes how the bot talks, not what it may do; it applies `bots.soul.apply {bot, organization, text, base, consentId}`, refused `soul_changed` if the soul moved past `base`: `{applied: false, base, changes: [{field, from, to}], card}`; the app's call applies at once |
| `bots.soul.revert.request` | agent, acts | `{bot, to}` | needs the `bots` switch; `soul_version_not_found`, `soul_unchanged` for the current version; an agent gets a `soul` card that applies `bots.soul.apply {bot, organization, to, base}` (`soul_changed` if the soul moved since): `{applied: false, to, base, changes, card}`; the app's call reverts at once |
| `bots.personal.install.request` | agent, acts | `{template?}` (only `assistant`) | needs the `bots` switch; the agent's organization must be the Assistant's (`wrong_organization`) and it must not be set up yet (`bot_exists`); a `bot_change` card (action `personal`) applies `bots.personal.install {template}`: `{applied: false, card}`; the app's call is `bots.personal.install` |
| `bots.skills` | agent | `{bot}` | `{bot, skills: [{name, description, source, origin, sha256, size, at, by, enabled, originChanged}], index, max, builtin: [name]}`; `index` is what a run sees (enabled skills, one line each, 300 characters a line and 4,000 in all); rows live in the store's `bot_skills` table (schema 22 imported any older `<data>/bot-history/<organization>/<bot>/skills.json`); `originChanged` re-reads an origin folder only when a file in it changed size or time |
| `bots.skill.get` | agent | `{bot, name, file?}` | `{bot, skill, files, text}`: `SKILL.md`, or the reference `file`; a skill whose files no longer match its pin is `skill_changed` |
| `bots.skill.preview` | agent (acts) | `{bot, from}` | `{bot, name, sha256, replaces, base, dropped, warnings, parts: [{kind: line|quote, text}]}`; reads a folder or `builtin:<name>` and installs nothing; an agent call needs the bots switch and is logged, gets the text only for `builtin:` or a folder in its own verified project that is not the owner's skills folder, and for the owner's skills folder only `{bot, name, sha256, replaces, base, files: [name], text: false}`; a `bots.skill.request` card from such a folder carries `change.private`, and every agent view of it (`consent.get`, `consent.mine`, the published change) leaves out the fact's `text` and `parts`; `quote` parts are file text or a line diff, hidden characters escaped, for the page to draw inside a rule |
| `bots.skill.request` | agent, acts | `{bot, from}` (`builtin:<name>` or an absolute folder) | needs the `bots` switch; an agent's folder must be a skill folder right under the owner's skills folder or inside its own verified project (`skill_source_outside`); the skill is read without following links (each file opened no-follow, checked as a plain file and read up to the cap; links, special and other files dropped and listed, a kept file over 200 KB refused `skill_too_big`) and checked (text only: `SKILL.md` and `references/*.md`; at most 10 files, 200 KB, 20,000 characters a `SKILL.md`, 50,000 a reference; no hidden characters, secret or `vault:` reference), staged outside the home under its SHA-256 (at most 20 waiting, `skills_staged_full`; a closed card's bytes are swept) and a `bot_change` card (action `skill`) shows, in order, what was left out, the SHA-256, then each file indented, or for a name the bot has, "replaces" and a line diff; `skill_unchanged` for the same bytes: `{applied: false, name, sha256, replaces, dropped, warnings, card}`; the app's call installs at once |
| `bots.skill.install` | app | `{bot, staged: sha256, source?, origin?, base?}` or `{bot, from, sha256?, base?}` | `{bot, skill, dropped, warnings}`; `sha256` (from `bots.skill.preview`) refuses `skill_changed` when the folder no longer has those bytes, and `bad_sha256` when it is not text; a `preview` field is refused (`use_skill_preview`); installs only the staged bytes whose SHA-256 the card carried (`skill_changed` otherwise, or when the installed skill is no longer `base`), copies into `skills/<name>/` (never a link) and saves the row and the new pin in one transaction (rows in the `bot_skills` table); an interrupted install or remove is rolled back on the next one; at most 40 skills (`skills_full`) |
| `bots.skill.remove` | agent, acts | `{bot, name, sha256?}` | from an agent (the `bots` switch on): `{applied: false, card}`, a card that names the skill; Allow, or the app's own call, deletes its folder, drops its row and pins the home again in one transaction, refused `skill_changed` if the skill's SHA-256 is no longer `sha256`. `off` is refused `use_skill_off`; the app may still send a boolean `enabled`, which acts as `bots.skill.off` |
| `bots.skill.off` | agent, acts | `{bot, name, on?: bool}` | `{bot, skill, removed: false}`; turns a skill off and keeps it (the `bots` switch on for an agent); only the app turns one back on (`on: true`, else `app_only`); a non-boolean `on` is `bad_request` |
| `bots.memory.undo` | app | `{bot, change}`, `{bot, forget: entry}`, `{bot, drop: staged entry}` or `{bot, clearForeign: true}` | `{change}`, `{dropped}` or `{cleared}`; foreign lines are masked, cut to 300 characters and the last 50 kept; the last 200 tombstones are kept; a forgotten fact is kept as a tombstone that Undo restores and that keeps it out of later proposals; Undo of an Undo works the same way; the change log is `<data>/bot-history/<organization>/<bot>/changes.jsonl`, outside the bot home |

## Checks

The Project Checks scorecard (phase 0): which of the seven check layers (`L1-shape` to `L7-judgment`) a project folder has, with the file, line and at most 120 characters behind each item. One group (`ChecksOps`) reads files only through `notchling_engine::checks`: it never runs a command, reaches the network or calls a model. Scorecards are kept in memory (up to 64 projects) until the daemon stops.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `checks.scan` | agent | `{path}` (an absolute folder) | `{scorecard: {project, scannedAt, detectorVersion, stacks, packages: [{path, stack, items: [{item, state}]}], layers: [{id, state, items: [{item, core, state, evidence: [{file, line?, text?}], packagesWith?, packagesOf?}]}], summary: {good, partial, of}, gateReady, filesCut}}`. Item `state` is `present`, `partial`, `missing` or `n.a.`; layer `state` is `good`, `partial`, `none` or `optional` (a layer with no core item and nothing found) |
| `checks.scorecard` | agent | `{path?}` | `{scorecards: [scorecard]}`: the kept one for `path` (scanned now when none is kept), or every kept one |
| `checks.config.get` | agent | `{path}` | `{project, file, found, sandbox, error?, unknown?, sets: [{name, hash, state, budgetSeconds, network, env, writes, scripts, steps: [{id, run, layer?, timeoutSeconds?}], files: [{path, sha256?}], approvedHash?, approvedAt?, approvedBy?, lastRun?: {at, hash, verdict, ms, sandboxed, steps: [{id, verdict, ms}]}} or {name, error, state: "invalid"}]}`. `hash` is the SHA-256 of the canonical set (resolved `extends`, argv, env names, network, writes and the SHA-256 of every repo script a step names); `state` is `approved`, `changed` (approved, then the bytes changed) or `not_approved` |
| `checks.config.approve` | app | `{path, set, hash}` | `{approved: {project, set, hash, by, at}}`; kept in the data folder, never the repo. A `hash` that no longer matches the file is refused (`bad_request`, `reason: stale`). Agents never approve. With a `consentId` from a `checks_approve` card the args must be exactly the card's (`needs_consent`) and the set must still hash to the card's `hash` (`stale`) |
| `checks.approval.request` | agent, acts | `{path, set, reason?, consent?: {reason?, expiresInMs?, key?, retryOf?}, dryRun?}` | `{state: "waiting", request}`; needs a verified session (`no_session`). Opens a `checks_approve` card showing the set, its steps, `network`, `writes` and the files hashed (`.notchling/checks.json` and each script with its SHA-256); `change.apply` is `checks.config.approve` with `{path, set, hash}`, so Approve approves exactly the hash shown. The card shows every step, `network`, `writes`, `env` and each file with its full SHA-256, never cut: a set too long to show in full is refused (`too_long`, with `field`). The same `consent.key` with the same request returns the first card; with another request it is refused (`key_reused`). A set already approved with its current hash is refused (`already_approved`); a bad file as for `checks.run`. Each set's last run is kept per project in `checks/runs/` under the data folder, so `lastRun` survives a restart; the file stays under 64 KiB. If the run can't be saved, `checks.run` still returns it, adds `saveError`, and `lastRun` shows it until the daemon stops |
| `checks.run` | agent, acts | `{path, set?, in?}` (`fast` by default; `in` is a git worktree of `path`: the set is approved under `path` and runs in `in`, `bad_request` when `in` is not a worktree of `path`) | `{run: {at, hash, result: {set, verdict, ms, sandboxed, network, steps: [{id, layer?, verdict, exit?, ms, output, outputCut}]}}}`; `verdict` is `pass`, `fail`, `timeout`, `error` or `skipped`. Only a set approved with its current hash runs (`needs_approval`, `reason` `not_approved` or `hash_changed`); a bad file is `bad_request` (`bad_config`, `no_config`, `no_set`); one run per project at a time (`unavailable`, `busy`). Without a sandbox (no `sandbox-exec`) nothing runs: `forbidden`, `reason: no_sandbox` (exit 4). Reads of `~/.ssh`, `~/.aws`, `~/.netrc`, `~/.config/gh`, `~/.gnupg`, `~/.docker/config.json`, `~/.kube`, `~/.claude.json`, `~/.claude`, `~/.codex`, `~/.gemini` and `~/Library/Keychains` are denied too. Each step runs argv only, in its own process group killed at its timeout or the set's budget, with only `env.pass` names and `TMPDIR` set to a per-run folder; on macOS under `sandbox-exec` with writes only in the project (never its `.git` or `.notchling`), the run's folder and `writes` (folders under the project or at least two levels under `~/`, never through a link, never `bin`, `.ssh` and the like), the network off unless `network: true`, unix sockets off, mach lookups limited to a short list, and Notchling's data folder and socket unreadable. Every repo file a step names (an argument, a `--flag=path` value, a `Makefile` for `make`, `package.json` for npm) is hashed whole; a link, an unreadable file or one over 4 MiB fails the set. The set is hashed again before each step, and a change stops the run. A shell behind a wrapper (`env`, `nice`, `timeout`, `xargs`, `sudo`, …) with `-c` is refused, and `env.pass` never passes `NOTCHLING_*` or a name with TOKEN, SECRET, KEY, PASSWORD, COOKIE or AUTH. Output is the last 64 KiB per step |
| `checks.gate.request` | hook | `{event, waitMs?}` (the Stop event; `waitMs` at most 60000) | `{gate: {verdict: "pass", why}}` or `{gate: {verdict: "block", reason, attempt}}`; only `notchling hook --gate` (client `hook`) whose process descends from the event's Claude Code session asks (else `forbidden`). It passes at once when `acting` is off, the event is not `Stop`, no `.notchling/checks.json` is at or above `cwd` (`no_config`), Gate on Stop is off for the project (`off`), the session is paused (`paused`), the chain spent its retries (`retries_spent`), the `fast` set is not approved with its current hash (`not_approved`, `hash_changed`), no sandbox (`no_sandbox`) or a run is going (`busy`). Otherwise it runs `fast` as `checks.run` does; a failure blocks with a short summary of the failing steps. A turn chain is the Stops joined by `stop_hook_active`; after `maxRetries` failures (3) it passes with `why: gave_up` and records one `checks_gate` card (`checks-gate:<session>:<ms>`); a new chain whose first failure has the same fingerprint as the last keeps counting. A run longer than `waitMs` passes (`timeout`) unless the project chose `onTimeout: block` |
| `checks.gate.status` | agent | `{path?, session?}` | `{projects: [{project, on, maxRetries, onTimeout, feedback, warmStart, warm?: {started, ready, joined, missed, cancelled, hitRate?}, saved?: {tokens, fixes, baseline, estimate: true}}], last: [{at, session, project, verdict, why?, reason?, attempt?}], cards: [{id, kind, session, project, cwd, attempts, detail, at}], chain?: {attempts, lastFingerprint, lastSummary, carded, paused, tree}, slot?}`; every project with a setting when no `path` is given. `saved` appears after three measured CI fixes and a gate fix in the last seven days. The baseline is the project’s median CI-fix tokens. For each gate fix in that week, add the baseline minus the fix tokens, with a floor of zero. A gate fix is a passing retry after a block by this gate (Claude Stop or opted-in feedback). A CI fix is the first measured passing turn after a failed Delivery train check on the same origin and head with local changes, or its direct fix commit, within seven days. Each failed head counts once. The daemon skips missing usage and keeps samples in `checks/saved.json`. `warm` counts warm start for the project (kept in `checks/warm.json`): runs started, turn ends that found the warm result `ready` or still running (`joined`), turn ends with no warm run of their tree (`missed`), and warm runs stopped by a newer edit (`cancelled`); `hitRate` is `ready` as a percentage of turn ends, given only after 5 turn ends. A local Codex or Antigravity session whose turn ends (the daemon's watcher sees its row go from working to completed, or, for Codex, a new `task_complete` or `turn_aborted` in its transcript) runs the same gate in its folder; rows of other machines are skipped; its rows use the session's row id (`codex:<id>`, `agy:<id>`) as `session`. Every answer that ran or reused a result (not the quiet passes: acting off, another event, no config, gate off) is also pushed as `checks.gate` on topic `sessions` with the same row as `last` |
| `checks.gate.set` | app | `{path, on?, maxRetries?, onTimeout?, feedback?, warmStart?}` | `{project: {project, on, maxRetries, onTimeout, feedback, warmStart, warm?, saved?}, slot?}`; `slot` says whether `~/.claude/settings.json` holds the `Stop` slot (`notchling hook --gate`): with the gate on and no slot nothing runs until the user runs Install Hook (`install.apply` with `gate_hooks`); Gate on Stop is off for every project until the user turns it on; kept in the data folder (`checks/gate.json`), never the repo. `maxRetries` is 1 to 5, `onTimeout` `pass` or `block`. `feedback` is `{codex?: bool, antigravity?: bool}` (`agy` also names Antigravity): a tool turned on gets a failing turn's summary as a queued reply (outbox, via `agent`), framed as tool output and cut at 2,000 characters, only while the session is still idle and never after an interrupted turn; off for every tool by default, when the result is only shown. `warmStart` (off by default) starts the fast set early: once an unpaused local session in the project has been quiet for 10 seconds after its transcript or Antigravity summary changed, and the tree (`git status` and `HEAD`) differs from the last one run, the daemon starts the run without waiting; the turn end then uses its result when the tree is the same. A newer edit or a turn end on a newer tree stops a speculative run until a turn end has joined it. An unreadable tree or a failed start cannot supply a cached verdict. The watcher reads nothing while no project has both the gate and warm start on, or while acting is off |
| `checks.gate.pause` | app | `{session, paused?}` (`true` by default) | `{session, paused}`; a paused session's Stops pass (`paused`) until resumed or the daemon restarts |
| `checks.mistakes.list` | agent | `{path?, fingerprint?}` (a fingerprint needs `path`) | `{mistakes: [{project, fingerprint, kind, coded, source, count, total, sessions, threshold, first, last, examples, state, card, rule, declinedMs, builder?, proposal, repo?, brief?}]}`; `count` and `sessions` over the last 14 days; `brief` only with a fingerprint; a row recorded under `owner/repo` (CI, the merge train) shows under the local project whose `origin` is that repo, with `repo` set; `builder` is `{tool, model?, branch, folder, startedMs, state: running\|done\|failed, code?, error?, head?, pull?}`; the row turns `ruled` (rule `pr-<n>`) when the merge train lands a pull whose head is the builder's `head`. Guard denials (under the git root of the session's folder) and review findings are recorded quietly too. Read only: rows recorded quietly (train ejections, guard, reviews) raise their card on the next sweep (every 10 minutes, and after a gate run or `record`). Gate retries in one session count once; a replayed hit is dropped; local rows are keyed by the main project of a worktree; a card that lapsed is offered again after 14 days; an unreadable ledger file is left as it is and writes are refused |
| `checks.mistakes.propose` | agent, acts | `{path, fingerprint}` | `{mistake, card}`; raises the Make it a check? card now, below the threshold; refused for `accepted`, `ruled` and `never` |
| `checks.mistakes.record` | agent, acts | `{path, source?, session?, run?, file?, fileLine?}` and one of `{tool, code}`, `{test, tool?}`, `{job, step?}`, `{guardRule}`, `{category, rule?, file?}`, `{line, step?}` | `{mistake, card}`; `source` is `gate`, `ci`, `review` (default) or `guard`; the card is raised at 3 hits in 2 sessions within 14 days, 5 for a print without a tool code, never again for 30 days after Not Now and never after Never |
| `checks.mistakes.answer` | app | `{path, fingerprint, answer: write\|not_now\|never\|ruled, rule?, tool?}` | `{mistake, brief?}`; `write` marks it accepted, saves the builder brief under `<data>/checks/briefs/` (its path in `brief`) and starts the builder as `notchling delegate <tool> --model <m> --effort <e> --write` (with `--timeout 3600`) with the Delegation pool's pick for the `code` role (`claude` adds `--account auto`; `tool` only narrows the pick to `codex`, `agy` or `claude`) in a new worktree cut from `origin/HEAD` on `agent/check-<slug>` (a retry adds the start time) under `<data>/checks/worktrees/`, recorded in `builder`; refused for `never` and `ruled` rows, while a builder runs, and when no local clone of the project is known; `ruled` records the rule id; the card is withdrawn |
| `checks.evals.list` | agent | `{path?}` | `{evals: [{id, eval?: {id, task, start, subject, gradeSet?, measure, fakes, trials, judged, judge?: {tool: codex\|agy, model?, effort?, prompt?}, unknown}, error?}], runs: [{eval, run, project, atMs, state: asked\|running\|done\|failed\|declined, arms, trials, model, tool?, judgeModel?, results: {with, without: {trials, pass, tokens, secs, toolCalls?, score?}}, verdict?: keep\|drop\|harmful\|toolable\|unclear, fingerprint?, card?, cost: {tokens, runnerSecs}, judged, checked, error?, trialRows}]}`; `evals` only with `path` (read from `.notchling/evals/<id>/eval.json`); the last 20 runs, newest first, kept in `<data>/checks/evals.json` |
| `checks.evals.run` | agent, acts | `{path, eval, trials?}` (`trials` 5 to 20, the eval's own count by default) | `{run, existing?}`; an agent's run is `asked` and raises a Run eval card (Run It starts it, Not Now marks it `declined`); an agent asking again for the same eval, trials and files while its card is still open and under 7 days old gets that run back with `existing: true`; the app's runs at once, and a run that can't start is `failed` with its `error`. The run keeps `evalHash` (eval.json and the subject); Run It refuses and fails the run when either changed, or when the grade set is no longer approved, and moves `asked` to `running` in one store update so it starts once. Each trial runs in its own worktree cut from the eval's `start` in a folder under the system temp folder (outside home; a trial refuses to start when a `CLAUDE.md`, `CLAUDE.local.md`, `.claude/CLAUDE.md` or `.claude/rules` sits in any folder above it, symlinks resolved), removed after; the eval's `fakes` are copied in from the project, the subject laid in for `with` and removed for `without` (never through a symlink), through `notchling delegate claude --clean --no-checks --write --account auto` with the Delegation pool's `claude` pick for the `code` role; `--clean` runs Claude Code with `--setting-sources project,local --strict-mcp-config`, so no user rules or MCP servers. The grade set runs as `checks.run` with `in` set to the trial's worktree; pass is its verdict, fingerprints come from the mistake ledger's summarizer. An eval may name a `judge` (`tool` `codex` or `agy`, never `claude`, and a `model` outside the agent's family): after a trial's delegate succeeds, `notchling delegate <tool> --json` reads the worktree without `--write` and its last `Score: N` line (0 to 10) becomes the trial's `score`; the model is the eval's own or the Delegation pool's pick for the `review` role (none when that pick is a Claude model); each arm shows its mean `score`, the judge's tokens go into the run's cost but not the arms', and a score never changes the verdict. A trial whose delegate or grade fails keeps its tokens and seconds in the cost and carries its `error`. Verdict: `unclear` below 5 trials per arm, for a judge-only eval, or when any trial has an error or no token count, `keep` when `with` passes at least 2 in 5 more (or equal passes and 20% fewer tokens), `toolable` instead when every failed `without` trial has the same one fingerprint a check could catch (it raises the Make it a check? card), `harmful` when `without` passes at least 2 in 5 more, `unclear` when either arm passes more by less than that (the arms overlap), `drop` (no effect) otherwise. The app shows `keep` as Earns its place and `drop` as No effect. `needs_approval` when the grade set isn't approved, `unavailable` while another eval runs for the project or with no `claude` pick |
| `checks.evals.show` | agent | `{run}` | `{run}`: one run as in `checks.evals.list`, with its `trialRows` (each `arm`, `n`, `pass`, `tokens`, `secs`, `score?`, `judgeTokens?`, `prints`, `measures`, `error?`); `bad_request` for an unknown run |
| `checks.upgrades.list` | agent | `{path?}` | With `path`: `{project, jobs: [{id, stack, item, size, accept, itemState, packages}], runs}`, the catalogue jobs (`crates/engine/data/checks-upgrades.json`) whose item is `missing` or `partial` in a fresh scan of the folder; without: `{runs}` for every project. A run is `{project, job, item, state: asked\|running\|failed\|unfilled\|filled\|landed\|declined, before, after?, card?, builder?, updatedMs}` |
| `checks.upgrades.start` | agent, acts | `{path, job}` | `{upgrade, card}`; refused when the job does not fit the scan; raises the Start upgrade? card; Start on it does what `checks.upgrades.answer` `start` does |
| `checks.upgrades.answer` | app | `{path, job, answer: start\|not_now\|open, tool?}` | `{upgrade}`; `start` scans the folder, saves the brief under `<data>/checks/upgrade-briefs/` and starts the builder like the mistake ledger's Write It (Delegation pool's `code` pick, `--write`, a new worktree from `origin/HEAD` on `agent/checks-<job>`); when the builder ends, its worktree is scanned again: `filled` only when the item reads `present`, `unfilled` when it does not, `failed` when the builder failed; `open` opens the pull request of a `filled` run that has none (see `checks.upgrades.pull`) and stores its number in `builder.pull` and its link in `pullUrl`; a `filled` run turns `landed` when the merge train lands a pull whose head is the builder's `head` or whose number is `builder.pull`. After a pull is closed without merging, `not_now` clears the link and retires the local run so a new builder can start. It leaves the remote pull and branch alone. The pull card’s Not Now only dismisses that card |
| `checks.upgrades.pull` | agent, acts | `{path, job}` | `{upgrade, card, files}`; refused unless the run is `filled` with no pull yet, Opening pull requests is linked (not in fixtures), and the branch changes files against its merge base with `origin/HEAD`; raises the Open pull request? card; Open on it does what `checks.upgrades.answer` `open` does: the project's bot (the key from the Vault, the Bots and Vault switches on) writes the branch's changes through GitHub's Git Data API as one commit on that merge base (at most 300 files and 8 MiB, no `.git/` paths or submodules), on the builder's branch name, and opens the pull request against the default branch, where Delivery's train takes it; refused with `base_not_on_github` when GitHub lacks the merge base. Open checks files and paths for Vault secrets before uploading. It never moves or deletes a remote ref. A retry can recover a matching open pull. The description names changed sets and the Mac asks for approval at open and landing. Approval requires the same hash in the local checkout |

## `file_asks.rs`

An agent asks the user to edit a text file in Chat's editor (`notchling file edit-request`). The card's Open opens the file in Chat's file panel in edit mode; the agent learns only whether it was saved, never the file's text. The daemon reads the file once to check it can be edited and keeps nothing of it.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `file.edit_request` | agent, acts | `{path, reason, consent?: {expiresInMs?, key?, retryOf?}, dryRun?}` (`path` absolute) | `{state: "waiting", request}`; needs a verified session (`no_session`) and a reason (`no_reason`). The path is resolved (`..` and links) first, and the card, its `target` and `open.file_edit` carry the resolved path; the card's detail shows the full path and says whether it is outside the session's folder. `change` is `{action: "edit", path, secret, outside}`; `secret` holds when the asked name or the resolved one is a secret file name, and the card's `open` carries it as `file_edit_secret`. Any path the editor can't take (missing, a folder, over 1 MiB, not UTF-8 or has a NUL, unreadable) gets one answer, `not_editable`, so the agent never learns which; a relative path is `usage`. The same `consent.key` with the same path returns the first card, with another `key_reused`. When it ends, `consent.get` shows `result: {action: "edit", saved, done: true}`: `saved: false` when the editor was closed without saving |
| `file.edit_done` | app | `{consentId, saved}` | `{action: "edit", saved, done: true}`; ends the card as applied with that result (`needs_consent` if it is no longer waiting) |

## `delivery_ops.rs`

How a project delivers, from GitHub, and its `.notchling/delivery.json`. One group (`DeliveryOps`) serves four ops over a `Source` (the user's own `gh` in the daemon; a fake in tests). Nothing here needs a switch, and nothing writes to GitHub or to any repository: the numbers are read, and the last 52 snapshots of each project are kept in the data folder (`daemon/delivery-metrics`, one for each project, week and span of days; a second read in the same week replaces the first). `project` is `owner/repo` or the name of a project the bots know (`projects.list`); `metrics` and `status` without it use the projects the bots know and the projects with kept numbers.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delivery.metrics` | agent | `{project?, days?}` | `{projects: [{project, week, days, at, branch, config: {state, hash, problem}, complete, metrics, notes: [text]}], errors: [{project, reason, message}]}`; `days` is 1 to 90 and defaults to 30; reads the pull requests merged on the default branch (or the config's `branch`), the finished runs and the issues the pull requests close (150 at most, within 90 seconds), and keeps the snapshot. `complete` is false and `notes` says why when a list was cut, an issue was not read or the config is missing or broken (defaults are used). A named project that fails is the error itself; several that all fail return the first error; some failing give `errors` next to the `projects` that worked |
| `delivery.status` | agent | `{project?}` | `{projects: [{project, last, previous, trend}], hint?}`; reads only what was kept, never GitHub. `last` is the newest snapshot, `previous` a short summary of the one before, `trend` `{merged, mainRed, flakeRate}` as `last` minus `previous`, null when there is no earlier snapshot or it covered other days. `hint` says what to run when nothing is kept |
| `delivery.config.get` | agent | `{project, key?, set?: [{key, value}]}` | `{project, branch, path, state: missing\|valid\|broken, problem, hash, unknown, config, value?, edit?}`; the file as GitHub has it on the default branch, or the defaults when it is missing or broken; `value` is the one `key` (`size.t0Lines`, at most two parts); with `set`, `edit` is `{path, content, changes: [{key, from, to}], unknown}`, the new file the changes would make, and nothing is written. This is also what `notchling delivery config set` calls |
| `delivery.config.set` | app | `{project, changes: [{key, value}]}` | `{project, branch, path, content, changes, unknown, base: {state, hash}}`; the same preview for the app. It writes no file either; `changes` needs at least one pair |
| `delivery.config.preview` | agent | `{project, changes: [{key, value}], count?}` | `{project, branch, count, before: {T0, T1, T2}, after: {T0, T1, T2}, moved: [{number, title, from, to, lines, files}], complete, judged}`; makes the same new file as `set`, reads the last `count` (1 to 50, default 20) pull requests merged into the default branch with their files and commit counts, and tiers each with the file as it is now (`before`) and with the change (`after`); `moved` lists those whose tier differs. It judges paths, sizes and commits only, not capabilities or weakened tests, so a real verdict can be higher. `complete` is false when a list was cut. It reads GitHub and writes nothing |
| `delivery.config.propose` | agent (acts) | `{project, changes: [{key, value}]}` | `{project, pull: {number, url, branch, base}, adopt, base: {state}, changes, unknown}`; makes the same new file as `set` and, through the project's bot (the GitHub App key of the Secret Vault, released only when the user allows it, and only while the Bots and Vault switches are on), puts it on the branch `agent/delivery-config-<10 hex of the file's hash>` and opens a pull request into the default branch; the default branch is never changed. `adopt` is true when the project had no file. A tier change is T2 and needs the maintainer; the gate reads the file from the default branch, so nothing takes effect until the pull request lands. Errors besides the edit's own: `unchanged` (`bad_request`, the file already says this), and `failed` with reason `already_proposed`, `not_set_up`, `no_bot_project`, `no_app_id`, `switch_off`, `vault_off`, `key_denied`, `key_not_released`, `key_invalid`, `key_unavailable`, `github_auth`, `github_forbidden`, `github_not_found`, `github_rate` or `github_write`. A branch left on GitHub by a failed earlier try is reused when it has no open pull request: it is first reset to the default branch's tip, and a branch this call made or reused is deleted when its write fails. A refused pull request with none open is `github_write`, not `already_proposed`. Both switches are checked again before every GitHub call, so turning one off mid-call stops the rest (`switch_off` or `vault_off`). The call can wait for the Vault's approval (up to 300 s) before it writes, so a caller waits longer than for the other delivery ops (the app and the command wait 360 s). The command is `notchling delivery config propose <key> <value>... --project owner/repo` |

Errors are `bad_request` with a reason: `no_project` (none given, none known), `bad_value` (`days`, `project`, `key`, or `set` and `changes` of the wrong shape), and for an edit `no_such_key`, `read_only` (`version`), `bad_value` (the value does not fit), `unreadable` (the file on GitHub cannot be read as JSON) and `invalid` (the change gives a config that fails its checks). A GitHub failure is `failed` with reason `not_found`, `forbidden`, `rate_limited`, `github_unavailable` or `github_error`. The `notchling` commands are `delivery metrics`, `delivery status`, `delivery config get`, `delivery config set <key> <value>` and `delivery config preview <key> <value>... [--count <n>]` (`delivery_cli.rs`, text in `delivery_text.rs`, rows in `commands_delivery.rs`); all take `--project`, `--json` and `--socket`, `metrics` takes `--days`, and `config set` prints the new file and what changed and says nothing was written.

### `delivery_quarantine.rs`

The flaky tests a project's merge train leaves out (`DeliveryQuarantine`, over the same `Source` and `Proposer` as `delivery.config.propose`). The list is `.notchling/quarantine.json` on the default branch (its path is `quarantine.file` of the project's `.notchling/delivery.json`): at most 64 KiB and 200 entries, each `{test, check, os?, issue, added, expires, evidence}`, no other key. `quarantine.max` caps the live entries and `quarantine.days` sets how long one lasts. The merge train itself adds an entry when a check fails and then passes on its one re-run: it opens an issue per test and one pull request through the delivery App, never a commit to the default branch, and while a quarantine pull request is open it opens no other.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delivery.quarantine.list` | agent | `{project}` | `{project, branch, path, state: missing\|valid\|broken, problem, max, days, entries: [{test, check, os?, issue, added, expires, evidence, expired}]}`; reads GitHub and writes nothing. A file that does not parse is `broken` with `problem` and no entries |
| `delivery.quarantine.propose` | agent (acts) | `{project, test, reason}` | `{project, pull: {number, url, branch, base}, removed: [test], reason}`; takes every entry of `test` out and, through the project's bot (the Secret Vault releases its key only when the user allows it, as for `delivery.config.propose`), puts the file on the branch `agent/delivery-unquarantine-<10 hex of the file's hash>` and opens a pull request into the default branch; the default branch is never changed. `reason` is plain text of at most 200 characters and goes in the pull request. Errors besides `delivery.config.propose`'s: `not_found` (`bad_request`: no file, or the test is not in it) and `unreadable` (`failed`: the file on the default branch does not parse, so it is not rewritten) |

Errors are `bad_request` with reason `no_project` or `bad_value` (`project`, `test` or `reason` of the wrong shape). The commands are `notchling delivery quarantine list` and `notchling delivery quarantine remove <test> --reason <text>`, both with `--project owner/repo` (`delivery_cli.rs`; `remove` waits as long as `config propose`). CI leaves the live tests out with `tools/ci/quarantine_filter.py`, and `python3 -m guard lint` checks the file parses (`LINT-QUARANTINE-FILE`).

### `delivery_train_ops.rs`

The no-revert merge train of a project (`DeliveryTrainOps`, over a `Host`, the GitHub side: `delivery_host.rs` opens the real host as the project's delivery App (its key from the Vault, released only when the user allows it) and says why when the App or key is not set up, changing nothing; tests use a fake. Not built yet on that side: the poster of the `delivery-gate` check run, CI on `train/**` branches and quarantine pull requests). The train's own switch is in memory and off at every start; `delivery.train.run` turns it on or off, and while it is on the bots loop steps each known project once a sweep (so the bots switch must be on too). Each project's train state (phase, batch size, holds, ejected pull requests, quarantine pull requests to go first) is one document in the data folder (`daemon/delivery-train`). The train runs only when the project's `.notchling/delivery.json` on the default branch has a `phase` of 1 or more (see below); at phase 0 every step reports a plain reason and changes nothing. The train lands only pull requests that are approved at their head, past the gate and green, moves `main` only to the exact commit it tested (never a fresh merge, never a revert, never a retry until green), and a flake never lands.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `delivery.train.status` | agent | `{project?}` | `{on, projects: [{project, position, size, clean, next, landed, held: {project, prs: [{pr, reason}]}, ejected: [{pr, head}], priority, flakesInRow, failuresInRow, last, run}], hint?}`; reads only what was kept. `position` is `idle`, `building`, `testing`, `diagnosing`, `bisecting` or `landing` |
| `delivery.gate.status` | agent | `{project?}` | `{on, projects: [{project, at, main, postedNow, error?, prs: [{pr, head, tier, posted, reason}]}], hint?}`; reads only what the last gate pass kept, no network. The daemon posts the `delivery-gate` check on an open pull request head only while the train switch is on and `phase` is 1 or more, one pass per train tick (at most 10 posts), skips a head it already posted for, takes the tier from the tier classifier, and never approves or merges. `reason` is `posted_now`, `already_posted`, `queued`, `waiting`, `unavailable`, `draft` or the gate's own reason |
| `delivery.train.run` | app | `{project?, off?}` | `{on, projects: [report]}`; turns the switch on (or off with `off: true`) and takes one step for the project (or every known one); a report is `{project, position, steps, notes, error?}` |
| `delivery.train.hold` | agent | `{project, pr?, reason}` | `{project, pr, held: true, reason}`; holds the whole project, or one pull request, until a resume; `reason` is plain text of at most 200 characters. A hold made while a batch is testing stops its landing |
| `delivery.train.resume` | app | `{project, pr?}` | `{project, pr, held: false}`; only the user resumes. Nothing held is `not_found` |
| `delivery.train.ask` | agent, acts | `{reason, project?, expiresInMs?, key?, dryRun?}` | `{state: "waiting", request}`; needs a verified session (`no_session`) and a `reason` (`bad_value`). With the train off it opens a `delivery_train` card to turn it on (`change.action` `on`, for `project` or for every known project); with it on and a project held (the one given, or the only one) it opens a card to resume (`change.action` `resume`); with neither it is refused (`already_on`). A yes makes the app call `delivery.train.run` or `delivery.train.resume` with the card's `consentId` and the stored args, exactly as the user's own switch does; a card for something else, or one whose train changed meanwhile, is refused (`needs_consent`, `stale`). An agent never turns the train on or resumes it itself |
| `delivery.train.log` | agent | `{project?, limit?}` | `{events: [{at, project, kind, prs, sha?, reason?, waited?}], metrics: {last7, last30: {days, batches, prs, ejected, held}, medianWaitSeconds}, project?, hint?}`; `kind` is `landed`, `ejected`, `held` or `resumed`; newest first, `limit` 1 to 200 (default 20); reads the bounded history the train keeps in the data folder (`daemon/delivery-train-log`: the last 400 events). `medianWaitSeconds` is the median from the time a pull request was first seen ready to the time it landed, and is `null` until one has landed |

`phase` is a top-level key of the delivery file, an integer 0 to 3 that defaults to 0 when the file has none, read and changed with `delivery.config.get|set|preview|propose` like any other key (`notchling delivery config set phase 1`). It is the ceiling of what lands without a person:

| `phase` | What the train does | Counts as the approval |
| --- | --- | --- |
| 0 | Shadow: tier status, metrics and preview only; the train refuses to run | none |
| 1 | The train lands pull requests | only a review `APPROVED` at the pull request's current head by a login in `approvers`; a `CHANGES_REQUESTED` by an approver or the `reviewerApp` blocks |
| 2 | As 1, and T0 pull requests with a passing gate | also a gate verdict of T0 |
| 3 | As 2, and T1 pull requests the reviewer App approved | also an `APPROVED` at head by `reviewerApp`, only when the gate verdict is T1 |

Until the user says otherwise, 1 is the highest phase the train uses. Raising the phase is a change to `.notchling/delivery.json`, which is T2: an agent can only open it with `delivery config propose phase <n>` (the Vault asks the user to release the bot's key, and the user merges the pull request), and a lower phase takes effect once that pull request lands. Phase 2 does not yet check that every file is in the auto-merge zone, so it stays unused.

Errors are `bad_request` with reason `no_project` or `bad_value` (`project`, `pr`, `off` or `reason` of the wrong shape). The commands are `notchling delivery gate status` and `notchling delivery train status|run|hold|resume|ask|log` (`delivery_cli.rs`; `run` takes `--off`, `hold` takes `[<pr>]` and `--reason`, `resume` takes `[<pr>]`, `ask` takes `--reason` and the card options, `log` takes `--limit`).

The train also tells the Inbox, through notices that close with Done: a batch landed (the pull requests and the short sha), a pull request was sent back (with the reason), and the project was held after three failures in a row. The held notice has a Resume button that clears the hold (only the app's answer counts). Each of these is also an event in the log.



`lanes.restart_service` (app tier, needs Act on Sessions): stops the Claude Code background service of one lane, the one whose `CLAUDE_CONFIG_DIR` is that lane's folder, with `claude daemon stop --any`. If that cannot reach the service (it answers `EAUTH` because its `daemon/control.key` is gone), the daemon ends the supervisor named in the lane's `daemon.status.json`, only when `ps` shows the recorded start time. Claude Code makes a new key at the next start. It ends the lane's running sessions, so the app confirms first and an agent asks with `accounts.request` action `lane_restart_service`. `session.new` and `session.resume` on a lane answer `failed` with reason `daemon_auth`, the field `lane` (the lane's name) and the plain line "This lane's Claude Code background service lost its key. Restart it to start sessions here." when Claude Code answers `EAUTH`; on the main login the raw text stays.
