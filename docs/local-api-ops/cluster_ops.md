## `cluster_ops.rs`

Cluster plan B ([plan](../superpowers/plans/2026-11-13-cluster-v1-b-nodes.md)): this machine as a node of one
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
- `warning` is `null` or the one text `notchling_cluster::versions::compat` gives when the node's Notchling or tool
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
answers them as an unknown op. The receiver checks the sender against `notchling_cluster::policy::RULES` (the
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

Cluster plan C ([decision XXXX](../decisions/XXXX-cluster-secrets-and-logins.md)). `ClusterState.vault` is the vault node, the Mac whose Keychain holds the vault.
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
