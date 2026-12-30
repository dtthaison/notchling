## `account_asks.rs`

Account and lane requests ([design](../superpowers/specs/2026-11-21-agents-first-design.md), Phase 7). An agent changes accounts and lanes only through one op, and the user says yes on a card. `lanes.summary` is the matching free read.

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
| `move` | `{session, to: <lane>\|"main"}` for Claude Code, `{session: "codex:<session>", to: <account>\|"active"}` for Codex (a session on another machine, `node:`, is `bad_value`) | `session.move` |
| `refresh` | `{account}` (Antigravity only, an account that is not in use) | `providers.refresh` |
| `lane_create` | `{account}` | `lanes.create` |
| `lane_remove` | `{lane}` | `lanes.remove` |
| `lane_switch` | `{lane, account}` | `lanes.switch` |
| `lane_restart_service` | `{lane}` | `lanes.restart_service` |
| `login` | `{account}` (Claude Code; a lane's account or the main login's, else `bad_request` reason `not_in_use`) | `accounts.login` |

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

A Codex `move` follows the op's own organization rule before any card, also for a session whose account was removed: its organization is then the recorded one while that still exists, else the one its folder is assigned to. If that isn't the caller's the answer is `never`; if it isn't known only `to: "active"` is left, and any other target is `unknown_owner`. `change.from` and `change.fromRecord` are then `removed` and the card says "a removed account": no id of it is given. While the record of that session is damaged the answer is `bad_request` reason `unavailable`: a move by the user in the app repairs it, an agent's never does.

Planning makes no slow or outward call: it reads only the saved accounts, the lanes, the providers' state, the agents, the organizations and the switches, never the Keychain, `ps` or the network. A Codex `move` also reads the record of which account each session uses and, for a removed account, the first line of that session's rollout. A dry run opens nothing, runs nothing, follows nothing and writes nothing.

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

The `notchling` words (`accounts_cli.rs`): `notchling accounts switch <account>`, `add claude|codex|agy`, `remove <account>`, `refresh <account>` (Antigravity, an account not in use), `login <account>` (Claude Code, a paused or signed-out login in use), `move-all <account>|main`, `move <session> <lane>|main`, `notchling lanes create <account>`, `lanes remove <lane>`, `lanes switch <lane> <account>`, `lanes restart-service <lane>`; each takes `--reason`, `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run` and `--json`. `notchling lanes list` reads `lanes.summary` and `notchling accounts` stays the read of `accounts.summary`. The done line is `Done: <words> (the user said yes).`, then `New account: <id>`, `Moved: <n>, errors: <n>`, `Lane: <id>` or, for `login`, how it ended, when the result has one. A `login` card is applied only when `accounts.login.ended` says `signed_in`, and fails with its message otherwise. A slow `accounts add` exits 6 when `--timeout` runs out, and the agent follows the request with `notchling consent <id>`. The fourteen app ops (`accounts.switch`, `accounts.add.begin`, `accounts.login`, `accounts.remove`, `accounts.move_all`, `lanes.create`, `lanes.remove`, `lanes.switch`, `lanes.restart_service`, `providers.switch`, `providers.add.begin`, `providers.refresh`, `providers.remove`, `session.move`) stay app tier and are listed as `app_ui` in `docs/agent-paths.md`.
