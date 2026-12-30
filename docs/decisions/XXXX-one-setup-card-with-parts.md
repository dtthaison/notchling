# XXXX: One setup card with parts to tick

## Context

Setting up a project today takes separate Inbox cards: `notchling checks setup` asks once for `.notchling/checks.json`, its check sets, Gate on Stop and the Stop hook, and each upgrade job (`notchling checks upgrades start`) raises its own card. A user who wants checks and a few safe improvements gets a pile of prompts instead of one decision.

The consent store already supports cards with parts to tick (`install` and `cost_profile`), and `checks_approve` is already limited to the Mac for Allow. Upgrade jobs already have a catalogue, a fit test against the scorecard, a job store (`Jobs`) and a branch builder (`start_job`).

## Decision

- **One card, several exact approvals.** `checks_setup` is a new Mac-only consent kind with parts. The checks are one part; up to eight fitting upgrade jobs follow, with up to the first three small (`S`) jobs in catalogue order ticked at first. Nothing that sends the user's messages to a model is ever ticked. Each job part carries its id, stack-qualified title, catalogue `rev` and the SHA-256 of its rendered brief; the checks part keeps today's exact file bytes and set hashes.
- **Only ticked parts run, and each part stands alone.** The checks part keeps today's order and rules (write the file, approve its sets, run once, gate on, Stop hook). If the first run fails, the gate stays off and the checks part reports `pending` with `pendingGate`, `failedStep` and `firstLines` kept in the stored note. Every other part reports `started`, `queued`, `failed` or `skipped` (`stale` or `already_taken`). One part that fails or drifts after the card opened never stops the others. The card ends as failed when no part succeeded and as partly done when some did.
- **Sequential jobs gated on acting and consent.** Ticked jobs go into a persistent queue on this Mac (`checks/setup_queue.json`), each row carrying its consent id. An unreadable queue file returns an error and is left untouched. Waiting jobs start only while acting is on, one at a time via `Jobs` and `start_job`, moving to the next when the one before ends whatever its end. Before a job starts, its consent must exist as allowed on this Mac for this project and list that job, `rev` and brief hash; a card that a restart withdrew while Allow was being applied still counts, because its use is on record. A closed card is kept for 7 days, so a job that waited longer fails and asks for setup to be run again. `start_job` also checks the approved brief hash against the worktree brief before launching; the card and the worktree are scanned by one rule (regular files only, without `vendor`, `build` and the other folders the scan skips), so an unchanged project gives the same brief twice. Skipped or refused waiting jobs are recorded in `Jobs` with their reason, and `checks.upgrades.list` lists waiting jobs as `waiting`, with `waitsFor: "sessions"` while Act on Sessions is off and `error` when the last try could not start.
- **Recovery after a restart deletes nothing.** Pending entries wait until acting is on and resume from a thread when it turns on (it is off at every start) and every 10 minutes while it stays on, one resume at a time. A `started` entry this process claimed is a launch in progress and is left alone; the claim goes when the job ends, even if the queue can't be written then, and when a launch panics. Not Now takes a waiting job out of the queue before it is put off, and a queued start under way is then refused. A `started` entry from an earlier process whose job row already launched after `queued_ms` (or with the same branch at `queued_ms`) is dropped and never started twice; any other goes back to `pending`. A leftover branch or folder stays where it is, whatever it holds, and the job takes a free name (`agent/checks-<job>-<now>`).
- **A git that failed decides nothing.** A clone without a base commit is scanned as empty. When git itself fails or times out, the card offers the checks without jobs and says so, a waiting job stays `pending`, and a built commit is `failed` with git's reason until the 10-minute sweep can read and judge it; after 24 hours the job ends as `failed` and may be offered again.
- **A start that can pass later keeps its yes.** When no account or model has room, `git worktree add` fails or times out, the disk is full, something is locked or a store can't be read, the job goes back to `pending` with the reason and this pass over the queue stops. What the failed `add` made is removed at once, or before the next try; nothing that was there before it is touched. A start that never passes (no base commit, every tool turned off, put off, a changed brief, no longer fitting, a yes that is gone) ends the job with its reason.
- **An old attempt goes only when nothing is lost.** Starting a job again, or Not Now on it, still removes the last attempt's worktree and branch, but never with uncommitted files, with ignored files outside the few folders that hold only build output or caches (`target`, `node_modules` and the like, at any depth, when git ignores the folder itself), or with commits that no other branch, remote branch or tag holds.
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
- A `started` job interrupted before its `Jobs` row is written runs again under a free name, never twice at once. Its leftover, and any old attempt that holds work, stays on disk until someone removes it by hand.
- Existing `checks_approve` callers, Inbox offers and tests keep working unchanged.

## Status

Proposed. Builds on [0020](0020-agents-change-settings-by-class.md) and the checks setup card (#738, lane 2, slice 1). The maintainer settles it by merging the change that brings it.

## Date

2026-12-30
