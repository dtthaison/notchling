# XXXX: One setup card with parts to tick

## Context

Setting up a project today takes separate Inbox cards: `notchling checks setup` asks once for `.notchling/checks.json`, its check sets, Gate on Stop and the Stop hook, and each upgrade job (`notchling checks upgrades start`) raises its own card. A user who wants checks and a few safe improvements gets a pile of prompts instead of one decision.

The consent store already supports cards with untickable parts (`install` and `cost_profile`), and `checks_approve` is already limited to the Mac for Allow. Upgrade jobs already have a catalogue, a fit test against the scorecard, a job store (`Jobs`) and a branch builder (`start_job`).

## Decision

- **One card, several exact approvals.** `checks_setup` is a new Mac-only consent kind with parts. The checks are one part; up to eight fitting upgrade jobs follow, with up to the first three small (`S`) jobs in catalogue order ticked at first. Nothing that sends the user's messages to a model is ever ticked. Each job part carries its id, catalogue `rev` and the SHA-256 of its rendered brief; the checks part keeps today's exact file bytes and set hashes.
- **Only ticked parts run, and each part stands alone.** The checks part keeps today's order and rules (write the file, approve its sets, run once, gate on, Stop hook). Every other part reports `done`, `started`, `queued`, `failed` or `skipped` in the result. One part that fails or drifts after the card opened never stops the others.
- **Sequential jobs that survive a restart.** Ticked jobs go into a persistent queue on this Mac (`checks/setup_queue.json`) and start one at a time via `Jobs` and `start_job`, moving to the next when the one before ends, whatever its end. On daemon start, already-started entries are dropped and never started twice; pending entries resume in order.
- **On/off stays on this Mac.** Only `.notchling/checks.json` lives in the repository. Setup state, approvals, job rows and the queue stay in this Mac's data folder.
- **The phone can only deny.** `checks_setup` has `answer_on: Mac`: phones may show the card and say Deny, while Allow stays on the Mac.
- **Old callers keep today's card.** Callers of `checks.setup.request` that ask for no parts still get the existing `checks_approve` card and meaning; `notchling checks setup` asks for parts by default and accepts `--parts <ids>`, `--no-jobs` and `--dry-run --json`.
- **Missing proof window.** A missing proof is only shown for the first four weeks after setup.
- **One pull request per setup waits for the next slice.** In this slice, each job's yes covers a builder on its own branch, never a pull request or a merge. Grouping a setup's jobs onto one shared branch and pull request comes next.

## Consequences

- Setting up a new project is one card with explicit per-part hashes and checkboxes.
- A drifted brief or check file skips only that part instead of throwing away the whole card.
- A daemon restart between queued jobs loses neither the pending queue nor the rule against running a job twice.
- Existing `checks_approve` callers, Inbox offers and tests keep working unchanged.

## Status

Proposed. Builds on [0020](0020-agents-change-settings-by-class.md) and the checks setup card (#738, lane 2, slice 1). The maintainer settles it by merging the change that brings it.

## Date

2026-12-30
