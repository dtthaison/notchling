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
| `accounts.switch` | app | `{id}` | as `accounts.list` |
| `accounts.add.begin` | app | `{}` | `{login, url}`: open `url` in the browser |
| `accounts.add.finish` | app | `{login, cancel?: bool}` | `{login, state: "waiting" \| "added" \| "failed" \| "cancelled", account?, error?}`, after up to 4 s |
| `accounts.remove` | app | `{id}` | as `accounts.list` |
| `accounts.move_all` | app | `{target: id \| null, dryRun?: bool}` | dry run `{plan: {jobs, closeLane, switchMain, signedOut}}`; else `{closedLane, switchedTo, moved, errors}` |
| `accounts.result` | app | `{ticket}` | the op's own reply, after up to 4 s; `{state: "working", ticket}` while it still runs |
| `lanes.list` | app | `{}` | `{lanes: [{name, path, accountID, email, folder, startCommand}]}` |
| `lanes.create` | app | `{account}` | `{lane}` |
| `lanes.remove` | app | `{name}` | `{removed: bool}` |
| `lanes.switch` | app | `{name, account}` | `{lane}` |

Every op that reads the Keychain or the network (`accounts.list {sync}`, switch, remove, Move
All, the lane ops) runs on its own thread ([`crate::accounts_late`]): one that takes more than
4.5 s answers `{state: "working", ticket, op}` (a sync answers the list as last read, with
`syncing: true`), and its reply comes from `accounts.result` and as `accounts.done`.

A refusal by the store (an account in a lane, no saved login, a Keychain error) is `failed` with
words for the user. After a change the list goes out on `accounts` as `accounts.changed`; a
sign-in's end as `accounts.add.ended`. Move All stops and resumes lane sessions too, so with any
to move it needs `acting` on as well.
