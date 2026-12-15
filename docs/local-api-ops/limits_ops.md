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
