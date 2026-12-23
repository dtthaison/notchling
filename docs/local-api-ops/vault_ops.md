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
| `vault.open` | agent | the args of `vault.use` and `io`: absolute path of a Unix socket the caller listens on | `{exit}` once the command has ended (`notchling secret --live`). Before it asks the user, the daemon connects to `io` twice and refuses (`bad_request`, nothing asked, run or sent) unless both sockets belong to the calling process. The first is the command's stdin and stdout, the second its stderr; output comes as the command writes it, every form of each value hidden as `[secret:name]`. Shutting down your write side closes the command's stdin. No time limit: the command and its process group end with the command, when the caller's API connection closes or when the vault switch goes off (exit 125). Never a value. macOS and Linux only |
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
