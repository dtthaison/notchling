## `cost_report_ops.rs`

`cost.report`: the Cost Check over the usage ledger (`<data>/daemon/usage.db`, [`notchling_engine::cost::ledger`]). Agent tier, read only, not switched. It reads the ledger and writes only the ledger's own rows: it first reads any transcript bytes added since the last pass, for at most 20 s.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.report` | agent | `{days?: 1 to 30, plan?: "api" or "subscription" or "auto"}` (14 days, `auto` by default) | see below |

```json
{"complete": true, "scanned": 1795176000.0, "ledger_calls": 41207,
 "report": {"days": 14, "from": 1793966400.0, "to": 1795176000.0, "plan": "unknown", "money": "api_equivalent",
            "totals": {"calls": 127307, "tokens": 25100000000, "cost": 10800.0, "unpriced_calls": 0},
            "by_role": [{"key": "sub", "calls": 103000, "tokens": 1, "cost": 8155.0, "cost_share": 0.76, "token_share": 0.7}],
            "by_model": [{"key": "claude-opus-5-5", "calls": 52000, "tokens": 1, "cost": 6036.0, "cost_share": 0.56, "token_share": 0.4}],
            "cache": {"main": {"five_min": 0, "one_hour": 9, "mixed": 0, "unknown": 1}, "sub": {"five_min": 1500, "one_hour": 0, "mixed": 0, "unknown": 2}},
            "findings": [{"id": "premium_subagents", "saving": 850.0, "saving_share": 0.079, "tokens_avoided": null,
                          "evidence": [{"name": "runs", "value": 282.0}], "detail": {"target": "claude-sonnet-5-5"}}],
            "not_worth": [{"id": "main_effort", "saving": null, "saving_share": null, "tokens_avoided": null, "evidence": [], "detail": {}}],
            "unknown": [{"id": "cache_ttl", "count": 120}], "saving": 1500.0, "saving_share": 0.14,
            "guard": {"days": 14, "total": 5, "sessions": 3,
                      "rules": [{"rule": "poll", "count": 3, "sessions": 2}]}}}
```

- `guard` counts the PreToolUse guard's findings in the window. `rules` groups them by rule (`model`, `review`, `cap`, `read`, `tree`, `poll`, `size`), with the sessions each rule touched. `sessions` counts distinct sessions across all rules. The report includes findings from both `log` and `block` and prints the section when `total` is above zero.

- `findings` are ranked by `saving`, biggest first; a finding whose price is missing has `saving: null` and comes last. `not_worth` holds the levers under the bar (1% of spend or $5) and the ones already low. `saving` over all findings counts each call once: a call a finding claimed is skipped by the ones after it.
- Dollar amounts are API list prices. `money` is `"estimate"` for `plan: "api"` and `"api_equivalent"` otherwise; for a subscription a client leads with `saving_share` and `tokens_avoided`.
- A `null` is unknown, never zero: `totals.cost` is `null` when no call had a priced model; `unknown` lists what the transcripts could not tell (`price`, `cache_ttl`, `agent_type`, `effort`), each with a call count.
- `cache` counts main sessions and helper runs by the time their own `cache_creation` numbers show: `5m` or `1h` is read from `ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens`, `mixed` has both, `unknown` has no split to read. The check never assumes an hour.
- `complete` is `false` when the first reading of the transcripts hit the 20 s budget; ask again for the rest.

### The guard hook

`notchling hook --guard` runs locally without a daemon connection. Claude Code runs it on `PreToolUse` for `Bash|Read|Agent`, `SubagentStart` and `SubagentStop`. The hook reads `<data>/guard/policy.json` and queues one event per finding in `<data>/guard/spool/`. The daemon imports those events into the ledger's `guard_events` table and keeps them for 30 days. Each event contains the time, session and agent IDs, tool name, rule and action.

- `log` is the default. It records findings and exits quietly. `block` also prints one `PreToolUse` JSON response with `permissionDecision: "deny"` and a short `permissionDecisionReason` when a finding's action is `block`. `note` and `correct` findings are recorded at either level. Fable requires a `[hardest]` tag or an `up:` reason inside brackets. The hook exits 0 with no output on a missing or invalid policy, bad input, a lock failure or the 200 ms deadline.
- `install.apply` includes `guard_hooks` by default. It installs the guard when Claude Code is covered by the Cost Profile, has been Set Up and `costGuard` is `log` or `block`. The setting is app-only. With `off`, the policy is removed and `guard_hooks` removes Notchling's guard entries.
- `cost.setup.apply`, `cost.setup.undo` and `cost.profile.set` update the policy and ask `install.apply` for `guard_hooks`. When the `install` switch is off, the policy update still takes effect for any installed guard hook.
