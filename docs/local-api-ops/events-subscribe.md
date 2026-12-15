## `events.subscribe` scoped topics and the session reads

Phase 2 of the [design](../superpowers/specs/2026-11-21-agents-first-design.md): an agent follows its own events instead of polling, and reads its own session's data. No consent class: every op here is a read.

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
