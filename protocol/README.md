# The bridge protocol: `agentconsole.v1`

How the Mac and the phone talk. This folder is the written spec; the code on both sides is checked against it.

| File | What it is |
| --- | --- |
| `agentconsole.v1.schema.json` | The JSON Schema (draft 2020-12): every request, answer and pushed event. The source of truth for the generated types. |
| `fixtures/*.json` | One real message per file. The Swift bridge writes the ones the Mac sends; the ones the phone sends are written by hand from what the phone's client sends. |
| `README.md` | This file: what the schema can't say (order of frames, binary frames, the rules for changing it). |

Generated from the schema by `python3 tools/protocol/gen.py`: `crates/protocol/src/generated.rs` (serde structs) and `apps/flutter/lib/core/protocol/generated.dart` (plain classes with `fromJson` and `toJson`). The phone app still reads the wire with its hand-written `apps/flutter/lib/core/protocol/models.dart`; a test pins the two to the same wire, and switching the app to the generated types is a separate change.

The protocol's name is `agentconsole.v1` because it began as the Agent Console app. Its Mac side is the bridge crate (`crates/bridge/src/`: `router.rs`, `hub.rs`; `wire.rs` is in `crates/transcript/src/bridge/`), and its phone side is `apps/flutter/lib/core/net/bridge_client.dart`.

## Transport

JSON text frames over a WebSocket, one message per frame, at most 256 KB each. The phone reaches the Mac either directly (TLS on port 47821, the certificate's fingerprint is in the pairing QR code) or through a Cloudflare tunnel. Nothing is served before `hello` or `pair`; a frame that is not JSON closes an unauthenticated connection, and five bad hellos lock the sender's address for a while.

A `chat.get` answer and a `chat` event are kept under that limit too. A message's `text` is at most 100,000 characters and ends in `…` when it was cut. `chat.get` answers with the newest messages that fit one frame and sets `hasMore` when it left older ones out, and a `chat` event with too many messages for one frame is sent as several events, in order. A message too large for a frame by itself is cut the same way. A user message that held pasted text (Claude Code's `[Pasted text +N lines]`) keeps the placeholder in `text` and, in the optional `pastes`, the full text of each pasted block in the order of its placeholders; a message cut to fit loses `pastes` first. An older Mac leaves `pastes` out and an older phone ignores it.

Three kinds of frame, told apart by their keys:

- **Request**, phone to Mac: `{"id": 4, "op": "chat.get", ...fields}`. `id` is an integer from the phone (any JSON value is echoed back).
- **Answer**, Mac to phone: `{"id": 4, "ok": true, "data": {...}}` or `{"id": 4, "ok": false, "error": {"code": "not_found", "message": "..."}}`. An answer has the request's `id`; one for a frame the Mac couldn't read has none.
- **Event**, Mac to phone, unasked: `{"event": "sessions", ...}`. Only after `subscribe` (and `open`, to any logged-in phone).

The answer's `data` depends on the op, so the schema names it `<Op>Response`. The fixtures are named after the schema definition they are an example of: `ChatGetResponse.json`, and `ChatGetResponse.before.json` for a variant.

## Ops

| Op | Request (`<Name>Request`) | Answer `data` (`<Name>Response`) |
| --- | --- | --- |
| `hello` | `token` | `device {id, name}`, `version`, `cluster? {primary, term, nodes[]}` |
| `pair` | `code`, `device {name, platform?}` | `token`, `deviceId`, `version` |
| `ping` | | `time` |
| `sessions.list` | | `sessions`, `models?`, `stale?` |
| `chat.get` | `sessionId`, `subagentId?`, `limit?`, `before?`, `after?` | `messages`, `hasMore`, `reset?`, `stale?` |
| `viz.get` | `sessionId`, `entity?` | `suggested`, `webURL?`, `webCandidates?`, `flow?`, `diagram?`, `chart?`, `entity?` |
| `web.snapshot` | `sessionId`, `width?`, `url?` | `binary`, `bytes`, `format`, `url`; and `sent` |
| `session.message` | `sessionId`, `text`, `key?` | `sent`, `relayed?`; or `held` |
| `session.sendNow` | `sessionId`, `key?` | `sent`, `relayed?`; or `held` |
| `session.command` | `sessionId`, `command`, `key?` | `sent`, `relayed?`; or `held` |
| `session.image.begin` | `sessionId`, `bytes`, `caption?` | `uploadId`, `chunkBytes` |
| `session.image.chunk` | `uploadId`, `seq`, `data` | `received` |
| `session.image.end` | `uploadId` | `sent` |
| `commands.list` | `sessionId` | `commands`, `reason?`, `complete?` |
| `prompt.answer` | `requestId`, `allow?`, `choice?`, `text?`, `key?` | `answered`, `relayed?`; or `held` |
| `session.new` | `cwd`, `model?`, `modelId?`, `key?` | `started`, `relayed?`; or `held` |
| `chat.image` | `sessionId`, `imageId`, `maxWidth?` | `binary`, `bytes`, `format`, `imageId`; and `sent` |
| `session.takeover` | `sessionId`, `stopOriginal?` | `sessionId`, `resumed`, `stoppedPid?` |
| `projects.recent` | | `projects` |
| `inbox.list` | | `items`, `unread` |
| `inbox.answer` | `itemId`, `action` | `answered`, `state`, `answer?` |
| `work.list` | `project?`, `states?[]`, `limit?`, `before?` | `items[]`, `next?`, `bots? {enabled, waiting}`, `stale?` |
| `work.get` | `itemId`, `after?`, `limit?` | `item`, `tasks[]`, `events[]`, `notes[]`, `hasMore` |
| `work.proof` | `itemId` | `proof` |
| `work.steer` | `itemId`, `text`, `forBot?`, `key?` | `noted`, `n?` |
| `work.decide` | `itemId`, `action` (`approve`, `reject`, `park`, `retry`), `key?` | `state`, `formUrl?` |
| `work.stop` | `itemId?`, `project?`, `all?`, `key?` | `stopped` |
| `bots.stopAll` | `key?` | `stopped` |
| `bots.memory` | `bot`, `organization?` | `bot`, `entries[]`, `episodes[]` |
| `bots.journal` | `bot`, `organization?`, `day?` | `bot`, `day`, `days[]`, `steps[]` |
| `media.list` | `bot`, `organization?`, `kind?` | `bot`, `items[]` (`MediaRef`), `usedBytes?`, `maxBytes?` |
| `media.thumb` | `bot`, `organization?`, `mediaId`, `size?` | `mediaId`, `size?`, `mime`, `data` (base64 WebP) |
| `media.get` | `bot`, `organization?`, `mediaId`, `offset?`, `length` (at most 262144) | `mediaId`, `offset`, `total`, `sha256`, `eof`, `data` (base64) |
| `bots.actions` | `bot`, `organization?` | `bot`, `actions[]` (`BotActionCard`: `id`, `tool`, `actionClass`, `state`, `payload?` mail, table or text, `target?`, `plan?`, `initiator?`, `tainted?`, `private?`, `verdict?`, `why?`) |
| `bots.verdictEdit` | `itemId`, `text` (the new slot of a Verifier card's comment) | `ok`. Only a paired phone, and only while the bridge and the Mac are allowed to act, as `inbox.answer`; audited by action, never the text; an older Mac answers `invalid` with "No such op" and the phone says the edit belongs on the Mac |
| `bots.actionDecide` | `bot`, `organization?`, `actionId`, `answer` (`allow_once`, `allow_chat`, `edit`, `deny`), `payload?` | `action`, `paused` |
| `work.outputs` | `itemId?`, `bot?`, `project?`, `before?` | `outputs[]`, `hasMore` |
| `output.get` | `outputId` | `text`, `truncated`, `output?` |
| `held.list` | | `entries[]`, `notices?[]` |
| `held.cancel` | `heldId` or `key` | `cancelled`, `delivered?`, `inFlight?` |
| `held.confirm` | `heldId` | `confirmed` |
| `cluster.machines` | | `machines[]` (`id`, `name`, `online`, `canBeMaster`, `ready`, `setAt?`, `canResume`) |
| `cluster.promote` | `node`, `confirmed?` | `step?`, `relayed?`, `text?`, `needsConfirm?` |
| `subscribe` | `sessions?`, `inbox?`, `held?`, `sessionId?`, `subagentId?`, `lastMessageId?`, `phone? {deviceWindowId?, fps?, width?}` | `subscribed: true` |
| `unsubscribe` | | `subscribed: false` |

A `?` marks an optional field. "or `held`" is the answer a Standby gives instead when it holds the command, `{"held": {"id", "at"}}` (`HeldResponse`, below). The schema has the types, limits and descriptions.

A Notchling Agent session (`notchling agent`) is listed in `sessions.list` with `tool` `notchling`, an id that starts with `notchling:` and `control` `viewOnly`; `chat.get` reads its conversation and tool calls like a Codex session's. Until the Mac can answer these sessions, `session.message`, `session.sendNow`, `session.image.*` and `prompt.answer` refuse it as view only, and an older phone lists it as any unknown tool. No new field or op.

A session whose folder (`cwd`) no longer exists on the Mac that owns it carries `folderGone: true` in `sessions.list` and in the sessions event; the field is left out otherwise, and an older Mac never sends it. The phone says on the row and in the conversation that the folder is missing, and does not offer to reply to or resume the session. A session on another machine of a cluster never carries it (that machine's own bridge does).

A Notchling Agent session whose conversation is being compacted carries `compacting: true` in `sessions.list` and in the sessions event; the field is left out otherwise, and an older Mac never sends it. Its `state` stays what it was, `done` for a session that runs no turn: a compaction is not a turn, so there is nothing to announce as finished, even when a message waits for it. The phone does not show the field yet, and an older phone ignores it.

A personal bot's session carries `bot`: the bot's `name`, and from its soul the `title`, `avatar` (an emoji or two letters) and `colour` (`#rrggbb`), plus `paused`. Other sessions leave it out. An older phone ignores it and shows the same list; an older Mac never sends it. `bots.memory` and `bots.journal` read a personal bot's memory lines, its episodes (newest first) and one day of its journal; `bots.stopAll` stops every personal bot's running turn and, like `work.stop`, needs only the bridge and is written to `remote-log.jsonl`. An older Mac, or one with no personal bots, answers `invalid` and the phone hides them.

`bots.secrets` lists the Vault entries a personal bot may use (`BotSecretRule`: `entry`, `connector`, `owner`, `until`, `lastUse`, `usesThisWeek`, `ownerTurnsOnly`, `tainted`) and the entries it owns; never a value. `bots.secrets.revoke` ends one use, or all of the bot's when `entry` is left out, and stops its connectors; like `bots.stopAll` it needs only the bridge and is written to `remote-log.jsonl`. Sharing stays on the Mac: the phone has no op for it. An older Mac answers `invalid` and the phone hides the list.

A personal bot's message may carry `media`: a list of `MediaRef` (`id`, `kind`, `mime` read from the bytes, `size`, `width?`, `height?`, `durationMs?`, `thumbId?`, `name`, `aiGenerated`). Only the description travels; an older phone ignores the field and shows the text. `media.thumb` returns a thumbnail whole; `media.get` returns at most 256 KB from `offset` with the item's `total` and SHA-256, so the phone resumes after a drop and checks the whole file. The phone loads thumbnails by itself and a full file on a tap, and asks first above 20 MB on mobile data. `aiGenerated` items show the AI label. An older Mac answers `invalid`.

A session whose project has Gate on Stop turned on may carry `gate`: `{verdict, reason?, attempts, at?}`, the gate's last answer when the agent ended a turn (`pass`, `block` when the fast checks failed and the agent was sent back, `gave_up` after `maxRetries` failures, when an Inbox card asks the user). It is optional and additive: an older Mac never sends it, an older phone ignores it. The Mac fills it from the daemon's last gate answer for that session (kept in memory, so it is gone after a daemon restart).

An idle background job whose Claude Code has a suggested next prompt may carry `suggestedReply`: that text, trimmed. It is optional and additive: the Mac leaves it out while the job works or waits for an answer and when there is none, an older Mac never sends it, an older phone ignores it. The phone shows it as grey text in an empty reply box and puts it in the box on a tap of Use; it is never sent by itself. The Mac reads it from the job's `state.json`.

A Codex or Antigravity session whose last turn failed may carry `turnFailed`: why, with secrets and e-mail addresses masked and then cut to 300 characters or 8 lines, a cut one ending in `…`. It is optional and additive: the Mac leaves it out while a turn runs, after the next one starts and for a turn that was stopped, an older Mac never sends it, an older phone ignores it. The phone says it in that session's chat unless the chat's last turn already shows it. The Mac keeps it in memory, so it is gone after a daemon restart.

The maintainer bots' board (`work.*`, `output.get`). An older Mac, or one with no bots, answers `invalid` to each and the phone hides the board. The reads cut every word a model wrote: an item's title, detail and notes come as the Mac's app shows them to an agent, a steering note's text is null, a proposal's own words are replaced by a title built from typed fields, each string is stripped of control and invisible characters and capped, and a missing value is left out of the JSON. `work.steer` and `work.decide` need the bridge and the Mac to be allowed to act, as `inbox.answer` does; `work.stop` needs only the bridge. A repeated `key` on `work.steer` acts once. Each is written to `remote-log.jsonl` by action (`work.decide:approve`), never by text. `output.get` cuts the text at 60,000 bytes and refuses an output of outside data. `InboxItem` gains optional `workItem` and `project` on the cards of the bots (`work_approve`, `work_reject`, `work_retry`, `work_priority`, `plan`) so the phone can open the item's room; a card the Mac answers only on the Mac (`work_steer`, `output_change`) offers `open`, which a phone never presses, and no op opens a `plan` card. The wire says `forBot` where the Mac's op says `for`, a reserved word of Dart. A Builder item in `work.get` gains optional `progress` (step word `detail`, rounds, writer runs, checks time, head, `pr`, `checks`, `parkedUntil`, `weekShare`), `pr` (number, GitHub URL, draft), `checks` (passed, failed, running) and `proofReady`; `work.list` lists carry `bots.parkedUntil` and `bots.weekShare`. A PR link that is not on `https://github.com/` is never sent. `work.proof` returns the kept proof of an item (`proofReady`), cut and scrubbed like the other reads, and an older Mac answers `invalid`. `InboxItem` gains optional `grant` on a bot-change card for a grant: tools, paths, commands, network, publish, checks, writer, step-up and end time as typed fields, which the phone words itself; the card stays read-only (`open`). `InboxItem` gains optional `verdict` on a Verifier card: repository, issue number and link, outcome, trust, confidence, the exact comment Send posts, its `slot` (the part `bots.verdictEdit` may change), the Status move, the label, whether it closes the issue and whether its text may be edited; strings are stripped of invisible characters and capped, a link not on `https://github.com/` is left out, and an older phone shows the same card from its title, detail and its `send` and `discard` actions. Not in this version: a `work` event, the `subscribe` fields for it, `Session.workItem`, `output.preview` and `output.chunk`.

### Order of frames

- `hello` or `pair` first. `pair` waits for the person to approve on the Mac, so it can take minutes.
- `subscribe` with `sessions: true` sends one `sessions` event **before** its answer, then pushes changes about every 300 ms. With `sessionId` it pushes the messages newer than `lastMessageId` (all current ones count as known when it is absent).
- `web.snapshot` and `chat.image` answer twice with the same `id`: first the JSON that announces a binary frame, then the binary frame and `{"ok": true, "data": {"sent": true}}` (the Mac writes both without waiting for the first; they may arrive in either order). A client takes the first answer as the reply and the binary frame as the picture.
- A photo goes up as `session.image.begin`, any number of `session.image.chunk` (`seq` 0, 1, 2, in order, at most `chunkBytes` of data each, base64), then `session.image.end`.
- `subscribe` with `inbox: true` sends every inbox item as an `inbox` event with an `item` on the next tick, then one for each item that changes, and `{"event": "inbox", "removed": id}` for one that leaves. `inbox.answer` takes the first answer: `answered: false` says the Mac or another phone was first and gives its `state` and `answer`. `open` is never answered from a phone. A Mac without the inbox answers `invalid` to `inbox.list`, and a phone that never sends `inbox` gets no inbox event. An open item carries `needsYou`: the phone counts it, and lists it under Needs You, only when it is true or the item blocks a session, and never while its answer is still being applied (`outcome.state` `applying`); the rest are listed under Info. An older Mac leaves the field out, and the phone then counts every open item.
- A Mac in a cluster adds `cluster` to its `hello` answer: `primary` (a node id), `term`, and `nodes`, every Can Be Master machine with `id`, `name`, `addrs` (host:port of its bridge, each node's own port), `fingerprint` (of the certificate its bridge serves; empty and `addrs` empty until that node has published its bridge) and `online`. A phone that finds its Mac down tries the other nodes' addresses in order and pins the listed fingerprint. A Mac in no cluster, and an older Mac, send no `cluster`.
- A Standby answers `session.message`, `session.sendNow`, `session.command`, `prompt.answer` and `session.new` for the primary (each takes an optional `key`, up to 64 characters, the phone repeats on every retry: a retry of a command already held or sent is answered from that record, not sent again; without a key the request id plus the op and arguments stand in): `relayed: true` in the answer says it was sent on. When the primary can't be reached the answer is `{"held": {"id", "at"}}` instead: the command is kept on the Standby, sent once and in order when the primary is back (or after a promote), and one older than an hour waits for `held.confirm`. `held.list` shows them with `waiting` (only the phone's own: a held command, its list, `held.changed`, cancel and confirm belong to the device that sent it; a Standby keeps at most 50 per phone and 200 in all and refuses the next with `primary_unreachable`), and `notices` for the ones dropped (a closed question's answer: "<primary> closed that question before your answer arrived"). `subscribe` with `held: true` sends a `held.changed` event with the same fields now and on every change. Each `held.list` entry carries its `key` when the command had one, and `held.cancel` takes `{key}` in place of `heldId` (looked up among the calling phone's own commands): `cancelled: true` when it was held and is dropped, `cancelled: false, delivered: true` when it already went, `cancelled: false, inFlight: true` when the Mac is sending it right now and the result isn't known (it can't be cancelled), `cancelled: false` when this phone has no such command. `held.cancel` by `heldId` answers `delivered: true` for one that already went and `inFlight: true` for one being sent. A read answered from the newest snapshot set instead of the primary carries `stale`, the set's time in milliseconds, in `sessions.list` and `chat.get`.
- `cluster.machines` and `cluster.promote` are for the Machines popup when no primary can be reached; an older Mac answers `invalid` to both and the phone hides the popup. `cluster.machines` lists the cluster's machines as the Mac the phone reached knows them: `setAt` (the newest snapshot set a machine holds, in milliseconds since 1970) is known for the Mac the phone reached and, on the primary, for the others; elsewhere it is absent and the machine reads as one that controls jobs only. `cluster.promote` is answered by the Mac the phone reached, never held and never relayed to the primary, needs the Mac to be allowed to act, and answers `needsConfirm` (a risk text; ask again with `confirmed: true`), `relayed` (the old primary is reachable through another machine, `text` says so; nothing moved) or `step`. The inbox items of a cluster (`primary_unreachable`, `no_primary`, `primary_back`, `session_waits`) use the generic `inbox.answer` with the actions `move_here`, `move_anyway`, `take_back`, `keep`, `wait_for` and `continue_here`.
- A `prompt` event with a `prompt` is new; one with `resolved: true` and a `requestId` withdraws it.

## Binary frames

WebSocket binary frames, always 4 bytes of magic, a big-endian `uint32`, then a JPEG:

| Magic | Number | Sent |
| --- | --- | --- |
| `PHN1` | sequence, counting up | While `subscribe` has `phone`: the Mac's device window, a frame at a time (a frame offered while the last is still going out is dropped). |
| `WEB1` | the `web.snapshot` request id (0 when it is not a number) | After the JSON answer to `web.snapshot`. |
| `IMG1` | the `chat.image` request id (0 when it is not a number) | After the JSON answer to `chat.image`. |

## Errors

`error.code` is one of `unauthorized`, `not_found`, `view_only`, `invalid`, `busy`, `not_reachable`, `primary_unreachable` (with `error.primary`, the primary's name: a Standby couldn't reach it and has no copy of what was asked), `internal`. `message` is text for the person, in English; do not parse it. A code the receiver doesn't know is read as an unknown error, not a crash (the generated types have an `unknown` case).

## Rules for changing it

`agentconsole.v1` is **additive only**. The schema's `version` stays `agentconsole.v1`.

- A new field is optional, and an older peer ignores it. A new op is a new request definition and a new `Response`.
- Never rename or remove a field, change its type, or make an optional field required. That needs a new protocol version and the maintainer.
- Every object in the schema allows extra fields (`additionalProperties: true`): a receiver ignores what it doesn't know.
- **Required** means the Mac always sends it and every phone relies on it. A field that is optional in Swift, or that the phone reads with a fallback (`queued`, `images`, `subagents`, `tool`, and the like), is optional here, with a `default` where the phone has one.
- Fixtures use made-up ids, names and paths. The only random values in the Mac's answers (a device id, a token, an upload id) are replaced by fixed ones before a fixture is compared or written.

## Keeping it true

Three things hold the schema to the real wire:

1. `crates/bridge/src/fixtures_tests.rs` runs the real router, hub and encoders against a canned backend and compares every answer and event with its fixture. It feeds every phone-sent fixture to the router, which must accept it.
2. `tools/protocol/tests/` validates every fixture against the schema with a small validator, checks that every op the router handles and every event the hub sends is in the schema, and tests the generator.
3. The generated types are tested on every fixture: `cargo test -p notchling-protocol` (parse and write back the same JSON) and `flutter test test/protocol_conformance_test.dart` (the same, and also through `models.dart`).

`python3 tools/protocol/gen.py --check` fails (rule `GUARD-PROTOCOL-GEN`) when the committed generated files differ from what the schema produces. After a schema change run `python3 tools/protocol/gen.py` and commit the result; never edit the generated files by hand.

The steps for adding a field or an op are in the `add-protocol-field` skill.
