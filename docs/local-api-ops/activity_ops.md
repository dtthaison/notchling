## `activity_ops.rs`

What Settings > Activity shows: `activity.list`, over `notchling_engine::activity`. App tier, read only,
no switch, `OpSpec::APP_QUIET` (a success is not recorded; the page asks only on open and on Refresh). It
reads the Activity store (`daemon/events.db`), where the daemon wrote every event, and answers rows, newest
first. The first start after the upgrade imports the old `audit.jsonl`, `remote-log.jsonl` and
`account-log.json` once (rows marked `legacy`).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `activity.list` | app | `{kinds?, groups?, event_kinds?, session?, before_seq?, since?, limit?}` | `{rows: [{time_ms, source, kind, op, who, result, detail?, event, group, title, outcome, refs, seq, spooled, audit_n?, op_id?, provider?, cause?, action?}], truncated}` |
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
- `provider` is on `account.switched` and `account.login` rows only (`claude`, `claude_desktop`, `codex`, `agy`), with `cause` on a switch (`user`, `limit_auto`, `move_all`, `other` for one noticed outside Notchling) and `action` on a login (`added`, `removed`, `renewed_saved`).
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
