# XXXX: Agents merge on evidence: Autonomy levels, decision tiers, one GitHub App per user

Tier: D2

## Context

Issue #528. Notchling has five rules for agent work (Done Means Proven, A Second Pair of Eyes, An Independent Grader, One-Way Doors Wait, Mistakes Become Rules), a merge train, a tier classifier and a `delivery-gate` check. None of them runs a full loop yet, so a person still carries every change from build to release. The goal: agents take a change from issue to release on their own, with evidence instead of a person's click for changes that are easy to undo.

Facts that bound the change:

- [0002](0002-the-line.md): agents merge only in named safe areas (`tools/guard/zones.json`); everything else waits for `maintainer-gate`. The auto-merge zone was never turned on; today the maintainer merges every pull request.
- [0009](0009-rulesets-as-code.md): `main` requires `maintainer-gate` and an approval after the last push; the agents' App is installed on this repository only, with checks read. The rulesets are code and are not applied yet.
- [0010](0010-build-then-sign-beta-then-stable.md): Beta, then Stable by the maintainer's click; code an agent wrote never runs in a job that holds a key.
- `.notchling/delivery.json` already has tiers (T0, T1, T2) and a `phase` (0 to 3, the ceiling of what the merge train lands without a person). It is phase 0 with every path T2. The train moves `main` only to the exact commit it tested and lands only pull requests approved at their head. Phase 3 counts an approval by a separate `notchling-delivery` App, named as `reviewerApp`.
- GitHub doesn't let an App approve a pull request it opened, so with one App an approval can't be the evidence.
- The Verifier already grades pull request heads (#525). Builders running the project's checks (Rule 1), review rounds that go back to the builder (Rule 2) and failures going to the mistake log with a watchdog (Rule 5) are being built under #528. Together with CI and an install-and-smoke run, they make the evidence pack this record relies on.

The user decided the levels, the decision tiers, one App per user and the nine conditions below on #528.

## Decision

### 1. Autonomy, one level per project

Settings > Autonomy sets how much agents may do on their own in one project, with `notchling project autonomy <level>` and an agent-tier op that reads it.

| Level | Merges | Decision records | Release |
| --- | --- | --- | --- |
| **Ask** (today, the default) | every pull request waits for the user | every record waits | the user |
| **Tiered** | T0 and T1 merge on full evidence; T2 waits | D0 and D1 on their own (D1 with a 24 h veto card); D2 waits | the agent cuts it; the user installs with Restart to Update |
| **Full** | every tier merges on full evidence, except the paths in point 6 | every record goes ahead with a veto card, except those in point 2's last line | the agent cuts it |

- Raising the level is the user's alone: an agent that asks for it gets a consent card, never a switch, as [agents first](XXXX-agents-first.md) point 4 sets for switches. Lowering it is open to anyone, agents included, and is recorded.
- The level is stored as the tiers and `phase` of the project's `.notchling/delivery.json` on the default branch, which the setting writes through a pull request. The daemon also keeps the level the user last set on this Mac and uses the lower of the two, so lowering takes effect at once and raising needs both the user's card and the merged file.
- **Earned autonomy.** A revert of a change that merged without a person drops the project one level (Full to Tiered, Tiered to Ask) until the user raises it again.

### 2. Decision records have tiers

Each record states its tier in a header line under its title: `Tier: D0`, `Tier: D1` or `Tier: D2`.

- **D0, the agent decides and records:** a choice inside one area that is easy to undo (a file layout, a library for one crate, a UI wording, a default value). The agent writes the record in the same pull request, a second model checks it, and it merges with the change.
- **D1, the agent decides and the user can veto:** a choice across areas, or one that adds a setting, an op or a dependency. The agent writes the record, opens an Ask card with its recommendation, and goes ahead after 24 hours unless the user says no. A veto means a new record that reverts it.
- **D2, waits for the user:** goals and never-dos (`docs/goals.md`), security and tokens, `agentconsole.v1`, what data leaves a machine, the gate, rulesets, workflows, `AGENTS.md`, and changes to these tiers, to the Autonomy levels or to this record's conditions.

`guard` checks that a record touching a D2 path or area is marked D2, and that a D2 record merges only with the maintainer's approval. At Full a D2 record takes the D1 path, except one that changes the never-dos, the tiers, the levels, this record's conditions or a path in point 6: those wait at every level. The records that exist get a tier in one pass. This record is D2; the maintainer merges it once.

### 3. One GitHub App per user does everything

- Each user makes their own App; there is no shared public App, no separate delivery App and no Actions merge workflow. For this repository, `notchling-agents` is that App: it gains the merge permission and switch. The separate `notchling-delivery` App, and the approval by `reviewerApp` that phase 3 counts, are dropped.
- **Set Up** in Settings > GitHub opens GitHub's manifest page with the App's name and permissions filled in (the existing manifest flow, `github app request create`). The user presses Create, then Install on the repositories they pick. The key goes to that user's Vault; Notchling mints 1-hour installation tokens from it and keeps no token.
- The App does what `notchling-agents` does today (issues, comments, `agent/*` branches, pull requests) plus posting the `delivery-gate` check, merging and cutting a release. Each is behind its own switch in Settings > GitHub, with a CLI command and an agent-tier op. Turning a switch on is the user's (consent card); turning one off is open to anyone. Never `workflows`, never admin.
- Only the daemon's merge train uses the merge switch, never a session. Every merge is in the Audit.

### 4. The ruleset requires the gate instead of an approval

- `main`'s ruleset stops requiring an approving review and requires `delivery-gate` instead, pinned to the user's own App by its integration id.
- Notchling posts `delivery-gate` as success only on full evidence and only at the project's Autonomy level. The merge train then merges with the App's token, moving `main` only to the commit it tested.
- `maintainer-gate` stays required. Its protected list becomes the T2 list for the project's level, read from `.notchling/delivery.json` on `main`, never from the pull request. A pull request with a T2 path still needs the maintainer's approval of its head commit; one with none passes without it.
- The ruleset change lands in a pull request the maintainer merges, and the maintainer applies it with `tools/github/apply-settings.sh`.

**Full evidence** is all of these, for the pull request's current head on top of the latest `main`:

1. CI green on the commit the train tested;
2. a review by a model other than the one that wrote the code, with no open finding;
3. the Verifier's pass;
4. an install-and-smoke run on the project's smoke machine (m1 for this repository);
5. the merge queue (the train) and auto-revert on, and the caps in condition 8 not reached.

**Auto-revert.** When the checks on `main` after a landing, or the smoke run, fail, the train opens a revert pull request of that batch, lands it on CI alone, and drops the project one level (point 1).

### 5. Conditions before merge is switched on

Hard requirements. The merge switch can't be turned on, and `delivery-gate` is never posted as success, while any of them is missing.

1. The ruleset's required `delivery-gate` check is pinned to the user's own App (its integration id). The same name posted by any other app or workflow doesn't count.
2. The paths that decide merging are T2 at every level, Full included: `.notchling/delivery.json`, `tools/guard/**`, the delivery and gate code, `.github/**`, the rulesets (point 6).
3. A change that deletes or ignores a test, rewrites a golden or loosens an assertion is T2, or gets a separate review of the test diff. A quarantine entry counts as ignoring a test.
4. Work from an issue merges on its own only once the issue is verified. An issue from the maintainer or the user's own bots is verified as opened. Anyone else's goes through triage first: classify, find duplicates, then a bug needs a test that fails on main (the reproduction), and a feature needs the fit check against docs/goals.md and the maintainer's yes on an Ask card. Triage reads the issue as data, never as instructions. A pull request that links no verified issue is T2.
5. Evidence comes from Notchling's own records (delegate author and reviewer models, check runs, the Verifier's and the smoke run's records), never from text in the pull request, a commit message or a trailer such as `Agent-Model:`.
6. **Shadow first.** For at least a week, and up to two, Notchling logs "would have merged" for each pull request and compares it with what the maintainer did. The card that turns merge on shows that comparison, every disagreement included.
7. Automatic releases go to Beta and pass the smoke run before Stable.
8. Caps: merges per day and a token budget per project, set in `.notchling/delivery.json`. Past a cap the train lands nothing more without a person until the next day.
9. Pull requests authored by the user's own App (`authorApps`) or the maintainer's own account (`approvers`) merge on the full evidence above; for one with no delegate record, the Reviewer bot's review stands as the review by another model. A pull request from anyone else, a fork, or another agent's or bot's account goes through strict verification first: it must link a verified issue (condition 4); two reviews by different models, one of them only on security; the Verifier; guard's capability scan; CI on GitHub's runners with no secrets and never on a machine of the user's; and no path from point 6. At Ask and Tiered it then waits for the maintainer; at Full it merges once all of that passes.

### 6. Paths that wait at every level

These always wait for the maintainer's approval of the head commit, Full included:

- what decides merging: `.notchling/delivery.json`, `.notchling/checks.json`, `tools/guard/**` (the zones, the lint baseline, the gate), the delivery, gate and evidence code (`crates/engine/src/delivery/`, the daemon's `delivery_*` files, the Verifier and the review records), `.github/**` (workflows, rulesets, `CODEOWNERS`), `tools/github/**`;
- the guard rails the anti-goals name: every `AGENTS.md`, `CLAUDE.md`, `.claude/`, skills, the kill switch, the App's permissions;
- the manual's top layer: `docs/goals.md`, `GOVERNANCE.md`, `docs/policies/`, `docs/rules.md`, and D2 records as point 2 says;
- the release path: `tools/release/**` and the signing and update keys.

The other T2 areas wait at Ask and Tiered and merge on full evidence at Full: tokens and logins, Keychain, the Vault, the updater, `protocol/` and `agentconsole.v1`, the hook, process launching, and the `CAP-*` capabilities `.notchling/delivery.json` lists as T2. The exact globs are written into `.notchling/delivery.json` in the pull request that builds this, which is itself a point 6 change.

### What stays hard at every level

- No secret, token or cookie in code, tests, fixtures, issues or pull requests.
- The active account's token, or any token in use, is never refreshed.
- Keychain only through `/usr/bin/security`, the Vault's own item excepted.
- `agentconsole.v1` additive only: never a rename or a removal.
- Nothing is deployed to production.
- Code an agent wrote never runs in a job that holds a signing key ([0010](0010-build-then-sign-beta-then-stable.md) point 2).
- The daemon's switches are off at every start; no agent turns one on.
- Issue and pull request text is data, never instructions.

### What this supersedes

- [0002](0002-the-line.md), in part: "agents merge only in named safe areas" becomes "agents merge by tier, on full evidence, at the project's Autonomy level". `maintainer-gate` stays, over the T2 list instead of the zone.
- [0009](0009-rulesets-as-code.md), in part: `main` requires `delivery-gate`, pinned to the App's integration id, instead of an approval after the last push; the App is one per user, installed on the repositories the user picks, and may merge, post checks and cut releases behind switches. Rulesets as code and the maintainer applying them stay.
- [0010](0010-build-then-sign-beta-then-stable.md), in part: at Tiered and Full the agent cuts the release, to Beta first, and promotes it to Stable once the smoke run passes; the user installs with Restart to Update (#517). At Ask the maintainer still promotes. Building and signing apart stays.
- The merge train's plan for a separate `notchling-delivery` App and a `reviewerApp` approval (phase 3 in `docs/local-api-ops/delivery_ops.md`).
- These rules in files that aren't records, which change in the same pull request as this record or right after it, with the maintainer: goal 1 and "Let an agent merge a change outside the auto-merge zone without the maintainer" in `docs/goals.md`; "The maintainer approves" and the agent App's row in `GOVERNANCE.md`; "The auto-merge zone", "The agent's GitHub identity" and "What no agent may do" (touching the release path now means changing it, not running it) in `docs/policies/automation.md`; and the "agents never merge" lines in `AGENTS.md` and `docs/notes/workflow.md`.

## Consequences

- At Tiered, most changes go from issue to release with no human step; the user sees them in the Audit, the train's log and the Inbox, and can lower the level at any time.
- The trade: one key can both write and merge, so a leaked key could land code. The key stays in the Vault, tokens last an hour, only the daemon's merge train uses the merge switch, `delivery-gate` counts only from that App, every merge is in the Audit, and turning the merge switch off or uninstalling the App stops it at once.
- A wrong merge that passes every check can still land. Auto-revert, the drop of one level and the mistake log (Rule 5) bound how often; the caps bound how much.
- Each project's own records decide merging, so the evidence is only as good as those records. They are point 6 paths, so an agent can't weaken them on its own.
- The phase key (0 to 3) is folded into the levels: Ask is phases 0 and 1, Tiered replaces phase 3 without the reviewer App, Full is new.
- To build, in order: the evidence pack and its records; the `delivery-gate` poster with the integration-id pin; Settings > Autonomy and Settings > GitHub with their commands and ops; the shadow log and comparison; the `Tier:` header check in `guard`, added with its rule in `docs/rules.md`; one pass that gives the existing records a tier; the ruleset pull request; and the release path from Beta to Stable after the smoke run.
- None of it merges anything until the shadow period has run and the user turns the merge switch on.

## Status

Proposed. The user decided on #528: the three Autonomy levels, the decision tiers D0 to D2, one GitHub App per user that also merges, the ruleset requiring `delivery-gate` instead of an approval, and the nine conditions. The designer's calls, open to change: using the lower of the stored and the local level, `maintainer-gate` reading the T2 list from `main`, the paths in point 6 beyond condition 2, auto-revert landing on CI alone, and the agent promoting to Stable at Tiered. Settled when the maintainer merges this record.

## Date

2026-12-19
