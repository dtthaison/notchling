## `cost_profile_ops.rs`

The Cost Profile's Set Up ([decision XXXX](../decisions/XXXX-cost-profile.md)): one table of models and efforts, planned, applied, undone and checked per tool. Never `cost.report`; that name and `crates/engine/src/cost/` belong to the spend report.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `cost.profile.get` | agent | none | `{profile}` |
| `cost.profile.set` | app | `{preset?, picks?, habits?, tools?, guards?, guard?: "log", "off" or "block", reset?, expect?}` | `{profile}` after saving; `profile.guard` is `{level, set_up, on}` |
| `cost.setup.plan` | agent | `{consent?, wait?}` | `{on, plan}`; writes nothing |
| `cost.setup.apply` | app | `{consent?, wait?, parts?}` | `{on, applied, failed, results, plan}`; with `install` off, the plan and `message` |
| `cost.setup.undo` | app | `{tool, parts?}` | `{on, tool, results, conflicts}` |
| `cost.setup.check` | agent | `{resolve?: {id, choice: keep or restore}}` | `{on, rows, drift}`; `resolve` is app tier and needs `install` on |

- `profile`: `{preset, custom, tools, picks, habits, table, presets, floors}`; an app-tier caller also gets `guards`, `imports` (one `{source, kept, report}` per rule file read, the lines taken from it, each with where it went) and `imported` (the first of them, or `null`). Each hand-written rule file has its own action id, `claude.rules.replaced.<file>`, and a pointer file its path under `~/.claude`, `claude.pointer.<path>` (`claude.pointer.agents/CLAUDE.md`). `table` is `{role: {tool: {model, effort, own, notes} or null}}` for the seven roles and `claude`, `codex`, `agy`; `notes` say a floor raised a pick, a family moved, an effort clamped or a list was unchecked. `presets` is the same table for each preset.
- `set`: `picks` is `{"role.tool": "model effort" or null}`, `habits` `{name: number or null}` (each name has a range; outside it is refused), `tools` `{claude, codex, agy: bool}`, `guards` `{name: level or null}`, `reset` clears picks and habit edits. Everything else is refused, and the preset must be one of `saver`, `balanced`, `quality`.
- `consent` names parts of files the person owns that Set Up may change: `rules` (replace a hand-written model rule), `pstack`, `orchestrator`, `orchestrator_new`, `codex_agents`, `codex_config`. A part without its consent shows as `offer` with its diff and is not written. `wait` turns on the rule's `notchling wait` lines (off until that command ships).
- A plan action is `{id, tool, path, part: file or keys or block, kind: create, update, remove, unchanged, skip or offer, state, needs, reason, diff, keys, notes}`. To an agent, the `diff` of a `keys` action (`settings.json`, Codex's `config.toml`) is empty: it gets the changed keys and their before and after only.
- `apply` writes the record of a change to `daemon/cost-setup.json` before it makes the change (and a record it cannot save stops everything unchanged), makes a backup of every file it changes (`<file>.notchling-setup-<stamp>`, never replacing an existing file; a backup the record names is never pruned) and refuses a path with a link in it; the old rule files are removed only when their replacement was written; a damaged record is an error, not an empty one; a failure part way stops, keeps what was done and answers `failed` with the results as error data. `undo` per tool puts back each file, key and block from the manifest and reports a `conflict` for anything changed since, leaving it.
- `check` rows: `{id, tool, path, state: in_step, outdated, edited, missing, changed_by_tool, returned or skipped, detail}`.
- `notchling cost setup [--apply] [--consent a,b] [--wait] [--json]`, `notchling cost check [--json]` and `notchling cost undo <claude|codex|agy> [--json]` call these. Setup is a dry run without `--apply`. The command line is agent tier, so `--apply` and `undo` are refused with "Only the Notchling app writes these files"; exit 0 done, 1 refused or failed, 2 not running or a wrong command.
