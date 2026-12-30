# XXXX: One setup card with parts to tick

## Context

Setting up a project today takes separate Inbox cards: `notchling checks setup` asks once for `.notchling/checks.json`, its check sets, Gate on Stop and the Stop hook, and each upgrade job (`notchling checks upgrades start`) raises its own card. A user who wants checks and a few safe improvements gets a pile of prompts instead of one decision.

The consent store already supports cards with parts to tick (`install` and `cost_profile`), and `checks_approve` is already limited to the Mac for Allow. Upgrade jobs already have a catalogue, a fit test against the scorecard, a job store (`Jobs`) and a branch builder (`start_job`).

## Decision

- **One card, several exact approvals.** `checks_setup` is a new Mac-only consent kind with parts. The checks are one part; up to eight fitting upgrade jobs follow, with up to the first three small (`S`) jobs in catalogue order ticked at first. Nothing that sends the user's messages to a model is ever ticked. Each job part carries its id, stack-qualified title, catalogue `rev` and the SHA-256 of its rendered brief; the checks part keeps today's exact file bytes and set hashes.
- **Only ticked parts run, and each part stands alone.** The checks part keeps today's order and rules (write the file, approve its sets, run once, gate on, Stop hook). If the first run fails, the gate stays off and the checks part reports `pending` with `pendingGate`, `failedStep` and `firstLines` kept in the stored note. Every other part reports `started`, `queued`, `failed` or `skipped` (`stale` or `already_taken`). One part that fails or drifts after the card opened never stops the others. The card ends as failed when no part succeeded and as partly done when some did.
- **Sequential jobs gated on acting and consent.** Ticked jobs go into a persistent queue on this Mac (`checks/setup_queue.json`), each row carrying its consent id. An unreadable queue file returns an error and is left untouched. Waiting jobs start only while acting is on, one at a time via `Jobs` and `start_job`, moving to the next when the one before ends whatever its end. Before a job starts, its consent must exist as allowed on this Mac for this project and list that job, `rev` and brief hash; `start_job` also checks the approved brief hash against the worktree brief before launching. Skipped or refused waiting jobs are recorded in `Jobs` with their reason, and `checks.upgrades.list` lists waiting jobs as `waiting`.
- **Recovery after a restart.** Pending entries wait until acting is on and resume from a thread after the server is up (or when acting turns on). A `started` entry whose job row already launched after `queued_ms` (or with the same branch at `queued_ms`) is dropped and never started twice. Any other `started` entry is put back to `pending` only after removing a matching leftover branch or folder that holds no commit beyond the base and has no builder running in it; otherwise it is refused with that reason and nothing is deleted.
- **On/off stays on this Mac.** Only `.notchling/checks.json` lives in the repository. Setup state, approvals, job rows and the queue stay in this Mac's data folder.
- **The phone can only deny.** `checks_setup` has `answer_on: Mac`: phones may show the card and say Deny, while Allow stays on the Mac.
- **Old callers keep today's card.** Callers of `checks.setup.request` that ask for no parts still get the existing `checks_approve` card and meaning; `notchling checks setup` asks for parts by default and accepts `--parts <ids>`, `--no-jobs` and `--dry-run --json`.

## Later

- **Missing proof window.** Show a missing proof only for the first four weeks after setup.
- **One pull request per setup.** In this slice, each job's yes covers a builder on its own branch, never a pull request or a merge. Grouping a setup's jobs onto one shared branch and pull request comes next.

## Consequences

- Setting up a new project is one card with explicit per-part hashes and checkboxes.
- A drifted brief or check file skips only that part instead of throwing away the whole card.
- Waiting jobs never start while acting is off or without a matching Mac consent, and are recorded instead of vanishing if skipped or refused.
- A `started` job interrupted before its `Jobs` row is written is recovered safely without deleting unowned branches or commits, and without running a job twice.
- Existing `checks_approve` callers, Inbox offers and tests keep working unchanged.

## Status

Proposed. Builds on [0020](0020-agents-change-settings-by-class.md) and the checks setup card (#738, lane 2, slice 1). The maintainer settles it by merging the change that brings it.

## Date

2026-12-30
