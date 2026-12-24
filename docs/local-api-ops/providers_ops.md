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
| `providers.usage` | `{provider, refresh?: bool}` | `{"provider", "reports": {<account id>: {fetched, groups: [{name, bars: [{label, kind, percent, resets_at, projected?: true}]}]}}, "standing"?: {<account id>: {reached: "credits" \| "limit" \| null, credits: {unlimited, balance} \| null}}, "errors"?: {<account id>: why its limits cannot be read}, "calm"?: [<account id>], "refreshing"?: true}` (an id in `calm` has a note in `errors` that is no failure: show it as it is, without a warning) |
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
