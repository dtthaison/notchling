## `catalog_ops.rs`

The model catalog in the daemon (decision 0016, phase 1): one [`CatalogService`] owns the
engine's `Catalog` (the data file with the user's `catalog.json` laid over it) and the live
lists, and serves `catalog.get`. Agent tier, read only, not switched: it reads Codex's cache
file and the daemon's own cache, and the one thing it writes is that cache.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `catalog.get` | agent | `{tool: "claude" \| "codex" \| "antigravity"}` | see below |
| `catalog.roles` | app (quiet) | `{}` | `{roles, override}`, see below |

| Event | Topic | Body | When |
| --- | --- | --- | --- |
| `catalog.changed` | `tools` | `{tool}` | a fetch of Claude's list lands, or a loaded `agy acp` session reports options that differ from the cached ones |

```json
{"tool": "claude", "fetchedAt": 1794150245.0,
 "models": [{"id": "claude-opus-5-5", "name": "Opus 5.5", "tier": "current",
             "contextWindow": 400000, "efforts": ["low", "medium", "high", "xhigh", "max"],
             "defaultEffort": null, "price": {"input": 4.0, "output": 20.0, "cacheRead": 0.2},
             "borrowed": false}]}
```

- A `borrowed` model also has `borrowedFrom`, the known model whose price and window it uses.
- An unknown or missing `tool` is `bad_request`.
- Where each list comes from (the spec's table): Claude's is Anthropic's `GET /v1/models`, read
  with the main login's token and cached for a day; while none has ever been read (no token,
  or every fetch failed), Claude Code's own `additionalModelOptionsCache` in its main
  `~/.claude.json` (read only, re-read when its mtime changes); else the data file's. Codex's
  is the `models_cache.json` Codex keeps (re-read when its mtime changes); Antigravity's is the
  Model and Thinking Level options the last loaded `agy acp` session reported, cached.
  `fetchedAt` is when that list was fetched or seen (the file's mtime for Codex's and Claude
  Code's), `null` for the data file's list.
- A call for Claude when its list is due (a day old, or none) starts a fetch on a thread (one at
  a time) and answers from what it has; the fetch ends as `catalog.changed {tool}` on `tools`.
  It runs only while `accounts` is on, with the main login's access token read from Keychain by
  [`ClaudeAccounts::live_token`], which only reads the live login, never renews anything and
  answers nothing for an expired one. A failed fetch keeps the old list, and a try that found
  no token or failed is not repeated for [`RETRY_SECS`]. After the endpoint refused a login
  (400, 403 or 404; a 401 or 429 passes with time) the same token is not sent again for
  [`REFUSED_RETRY_SECS`] (a day), told by its SHA-256 fingerprint, never kept itself; a new
  live token is sent at the next try. The first failure of a run is logged
  to standard error by its status alone, never its body or the token. Chat asks at start, every hour and when
  a Claude picker menu opens, so the list is fetched about once a day while Chat runs.
- The user's `catalog.json` (beside the socket) fixes prices, windows and names, entry by
  entry; it never adds a model to what a session may start on. It is read once, when the
  daemon starts, so an edit applies at the next start (and the cost cache then reprices the
  models whose price changed). Its shape is the data file's, per tool (`claude`, `codex`,
  `antigravity`): `prices` (a list of `{"match": "fable-5-3", "input": 9.0, "output": 45.0,
  "cache_read": 0.3}` in dollars per million tokens; a Claude key may be bare or the full
  `claude-` id, another tool's is its whole id), `windows` and `names` (objects keyed by the
  full model id). An entry that doesn't parse, or a negative price, is skipped alone.
- Codex and Antigravity models also carry roles for `notchling delegate-models --for <role>`: `picks` (`{"model": "gemini-4-hydrogen", "effort": "high", "roles": ["review"], "use": "one line"}`) and `not_for` (`{"match": "flash", "roles": ["review"]}` or `{"effort": "ultra", "roles": ["review"]}`). In the override file a pick replaces the compiled-in ones for the same model id (empty `roles` removes them) and may name a model only the live list reports; a `not_for` entry replaces the one with the same `match` and `effort` (empty `roles` removes it). A role never lets a session start on a model the allowlist refuses; it only names one. The command line (`delegate-models`, no daemon) reads the same file; `--for` reads the data file, then the override, then the live list: a marked model that is gone gives way to the provider's own replacement (Codex's `upgrade`) or the newest live model of its family (the codename word, the number compared numerically: `gemini-4-hydrogen` to `gemini-4.1-hydrogen`), said in a `note:` line; a newer family model while the marked one is live is a note only. A `not_for` entry may name a `match`, an `effort` or both; a model or effort it excludes is never printed by `--for`, not even as a provider hint or family successor. A `not_for` entry for `review` covers `review-final`, `review-secrets` and every other `review-…` role too. For a role with two picks (`review-secrets`) the second is never the first model, never one the catalog marks not for review and never one whose pool is used up; when no model qualifies `--for` prints the one pick and a `note:` saying there is no second model. Each pick marked for a role is one seat and a role never prints more picks than it has seats: when a seat's own model is out, its stand-in is first a model the user's override file marks for that role, then the ladder; a seat whose model another seat already stands in with adds nothing; the no-second-model note comes once, after all seats, only for a role with two or more seats that ends with one pick because another had no room. `--for` takes `--for <role>` or `--for=<role>` and nothing else (an empty role or an extra argument exits 2); with `--json` it prints `{"role", "picks": [{"tool", "model", "effort"}], "notes", "error"?}`. A pick with empty `roles` in the override needs no `effort`. With the daemon running and accounts on, `--for` also reads each tool's pool (`delegate.quota_status` with `pool: true`) and picks the account too: it drops accounts that are signed out, not turned on for delegated work (Claude: `delegateClaudeAccounts`; Codex and Antigravity: `delegateCodexAccounts` and `delegateAgyAccounts`, where an empty or unset list means every account and the pool rows carry `off: true` for an account not on the list, with the note `turned off for delegated work`), past 85% of the 5-hour or weekly limit (a model's own week, like Opus, counts for a pick or job with that model, and for one that names no model, where the highest week counts; a bot's claim stops at 60% of the 5 hours and 70% of the week, and takes no account whose use isn't known), or holding a stored limit hit for the model's pool, then skips an account at its job cap (at most 2 live Gemini jobs on an Antigravity account; at most 1 live job on an account past 70% used) with a note saying why, and takes the best of the rest: first the accounts whose 5-hour use plus 10 points per live job is under 70% (an account with no reading is not one of them), among them the one whose weekly limit resets first (the week over all models, never one model's week; resets within an hour of the first one count as the same time; an unknown or past reset comes last), then the most room (the larger of 5-hour and weekly used, plus 10 points per live job, in bands of 10; unknown last), then the sooner next reset of any window, then the active login, then the listed order (for Claude the order of `delegateClaudeAccounts`, in the suggestion and in the claim). Among the accounts at 70% or more, that room comes before the weekly reset. For an Antigravity model the 5-hour use and the weekly reset are those of its own pool; for a seat as a whole the weekly reset is that of the report's first group. The pool question carries `config_dir` (the asking session's `CLAUDE_CONFIG_DIR`) and that account's row comes back `asking: true`, so a Claude pick leaves it out as the claim does. `delegate agy --account auto` ranks every login in this order (`pool::rank`). `delegate claude --account auto` uses `pool::rank_main_last`: it ranks the accounts that are neither the active login nor the asking session's, takes the active login only when none of those has room, and the asking session's only when no other account has. A Claude pick names the account that would take now. A Codex or Antigravity run with no `--account` stays on the active login while it has room, so the pick names the active login then, whatever the order says. An account list with every account at its cap is refused with `limit_reached` (`every account with room is at its job limit`). Cost per job is the same on every account of a tool, so it ranks models (the role ladder), not accounts. An active Codex or Antigravity login the stored hits already show as out gives way to another login the switch mode can reach. A tool with no account left is skipped like an out pool. Each pick then carries `account` (for Claude the id `--account` takes), `accountLabel`, `active` (false means the pick is not the active login; the job goes to it by itself, with no switch) and `reason` (`ann@work.com: 5h 12%, week 40%, 1 running`, followed by `, week resets Fri 9:00 PM` when the weekly reset decided the pick); text mode prints the reason as a `note:` line, and a Claude pick's line says `--account auto`, so the account is chosen from fresh numbers when the job starts (with only one account turned on, the line names it by the id `--json` gives). With no daemon or no pool the picks are unchanged.
- Codex and Antigravity models also carry roles for `notchling delegate-models --for <role>`: `picks` (`{"model": "gemini-4-hydrogen", "effort": "high", "roles": ["review"], "use": "one line"}`) and `not_for` (`{"match": "flash", "roles": ["review"]}` or `{"effort": "ultra", "roles": ["review"]}`). In the override file a pick replaces the compiled-in ones for the same model id (empty `roles` removes them) and may name a model only the live list reports; a `not_for` entry replaces the one with the same `match` and `effort` (empty `roles` removes it). A role never lets a session start on a model the allowlist refuses; it only names one. The command line (`delegate-models`, no daemon) reads the same file; `--for` reads the data file, then the override, then the live list: a marked model that is gone gives way to the provider's own replacement (Codex's `upgrade`) or the newest live model of its family (the codename word, the number compared numerically: `gemini-4-hydrogen` to `gemini-4.1-hydrogen`), said in a `note:` line; a newer family model while the marked one is live is a note only.
- `catalog.roles` is what Settings > Skills & Models shows under Models by Job: the choice `notchling
  delegate-models --for <role>` makes for each role, with where it came from. It reads the user's
  `catalog.json` afresh on every call (so an edit shows at once, unlike prices and windows, which
  are read at daemon start), the data file, Codex's `models_cache.json` (with its `upgrade` hints) and
  Antigravity's cached list. Read only, app tier, quiet.

  ```json
  {"roles": [{"role": "review", "choices": [
      {"tool": "antigravity", "marked": "gemini-4-hydrogen", "model": "gemini-4.1-hydrogen",
       "effort": "high", "source": "live", "note": "gemini-4-hydrogen is gone; using gemini-4.1-hydrogen (same family, newer)",
       "advice": "Review after each task. ...", "checked": true}]}],
   "override": {"path": "/…/Notchling/catalog.json", "state": "missing" | "found" | "unreadable"}}
  ```

  `roles` lists `review`, `review-final`, `review-secrets` and `spec-check` first, then any other
  role the catalog marks; a role with no pick has `choices: []`. `source` is `override` when the pick
  is the user's own entry, `live` when the marked model is gone and its successor stands in, else
  `built_in`. `model` is `null` when nothing live is in the marked model's family. `checked` is
  false while the tool's live list is unknown (Antigravity's, until a session reported it): `model`
  is then the marked one, not verified, or `null` with a `note` when the catalog says that model (or effort) is not for the role. `note` is English text from the engine, the same as the
  command line's `note:` line. `override.state` is `unreadable` for a file the loaders skip (not
  JSON, or not an object).
- The same catalog is read elsewhere in the daemon: `cost.summary`'s prices (`cost_ops`), the
  `session.new --model` check (`control_ops`, through [`CatalogService::starts`]: the
  built-in models plus the live lists, a Claude id in the shape `[a-z][a-z0-9.-]*` with an
  optional `[1m]`, or a current model's family name such as `sonnet`), the same check before
  the card of `session.start` and of a `session.continue` handoff, and the phone's `models`
  list and `modelId` (`bridge_backend`). A `/model`
  sent through `session.command` isn't checked against it yet.
