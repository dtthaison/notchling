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
| `accounts.move_all` | app | `{target: id \| null, dryRun?: bool}` | dry run `{plan: {jobs, closeLane, switchMain, signedOut}}`; else `{closedLane, switchedTo, moved, errors, notMoved?}`; `notMoved` is the reason when everything was put back, or when the lane closed but the main login couldn't be switched (`closedLane` is set then). Reason `moving` when another move is still running or one of the sessions is being started |
| `accounts.result` | app | `{ticket}` | the op's own reply, after up to 4 s; `{state: "working", ticket}` while it still runs |
| `lanes.list` | app | `{}` | `{lanes: [{name, path, accountID, email, folder, startCommand}], codexLanesSupported?, codexAccounts?, codexSessions?}`. `codexAccounts` is `[{id, opaqueId, label, organization, active, signedIn: true \| false \| null, limits, sessions}]` (`null`: not known). `codexSessions` holds every Codex session on an account of its own, by row id: `{account: {id, label}, organization?}`. `organization` is left out when it isn't known, also when the recorded one was deleted; `account.id` is `unavailable` for a session whose own entry in the record is damaged. `accounts.changed` carries every key of this reply but `codexSessions` |
| `lanes.create` | app | `{account}` | `{lane}` |
| `lanes.remove` | app | `{name}` | `{removed: bool}`; `failed` while a session or a terminal runs in the lane, and when the lane is gone but its folder stays on disk |
| `lanes.switch` | app | `{name, account}` | `{lane}` |
| `lanes.restart_service` | app | `{name}` | `{restarted: true, lane}` |
| `accounts.login` | app | `{account}` (raw id) | `{jobId, lane, folder, next}` |

Every op that reads the Keychain or the network (`accounts.list {sync}`, switch, remove, Move
All, the lane ops) runs on its own thread ([`crate::accounts_late`]): one that takes more than
4.5 s answers `{state: "working", ticket, op}` (a sync answers the list as last read, with
`syncing: true`), and its reply comes from `accounts.result` and as `accounts.done`.

A refusal by the store (an account in a lane, no saved login, a Keychain error) is `failed` with
words for the user. After a change the list goes out on `accounts` as `accounts.changed`; a
sign-in's end as `accounts.add.ended`. Move All stops and resumes lane sessions too, so with any
to move it needs `acting` on as well.

`accounts.login` (app tier, needs Act on Sessions): starts a Claude Code session for the lane that holds `account`, or for the main login when that holds it, so the person can sign in again there. It is refused with reason `not_in_use` when no lane and not the main login holds the account, at run time as well as at card time; it never falls back to the main login. The session starts in the lane's last session folder, else a project the lane's `.claude.json` already trusts, else `<data>/login-sessions/<lane or main>` (made if missing); never the home folder. That last folder is trusted in that lane's `.claude.json` only, by the usual trust step. `/login` opens a menu, which a background session cannot show and the outbox refuses, so nothing is queued: the reply's `next` says to open the session in a terminal and run `/login` there. `lane` is the lane's name or null; `folder` is where it started. It never refreshes a token. Stats for an expired account are reread each limits tick only when the login's token changed, else with a backoff of 10 s doubling to 5 min; a 429 or 5xx keeps it paused. The Accounts detail shows Log In for a paused or signed-out lane account when both Accounts and Act on Sessions are on; agents use `accounts.request` with action `login`.

`lanes.restart_service` (app tier, needs Act on Sessions): stops the Claude Code background service of one lane, the one whose `CLAUDE_CONFIG_DIR` is that lane's folder, with `claude daemon stop --any`. If that cannot reach the service (it answers `EAUTH` because its `daemon/control.key` is gone), the daemon ends the supervisor named in the lane's `daemon.status.json`, only when `ps` shows the recorded start time. Claude Code makes a new key at the next start. It ends the lane's running sessions, so the app confirms first and an agent asks with `accounts.request` action `lane_restart_service`. `session.new` and `session.resume` on a lane answer `failed` with reason `daemon_auth`, the field `lane` (the lane's name) and the plain line "This lane's Claude Code background service lost its key. Restart it to start sessions here." when Claude Code answers `EAUTH`; on the main login the raw text stays.
