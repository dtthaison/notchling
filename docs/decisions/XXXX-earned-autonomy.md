# XXXX: Earned autonomy: T0 and T1 merge with no person on a complete evidence pack

Tier: D2

## Context

Issue #528, Rule 4 "One-Way Doors Wait". [Agents merge on evidence](XXXX-agents-merge-on-evidence.md) set the Autonomy levels, the decision tiers and the evidence a merge needs. The user approved the next step: let low-risk pull requests merge with no person once the evidence is complete.

Facts that bound the change:

- `.notchling/delivery.json` was phase 0 with every path T2 (`"t2": ["**"]`), an empty T0 list and `deliveryAppId` null.
- The repository's Autonomy level comes from that file's `phase`; Tiered needs phase 3 (`TIERED_PHASE` in `crates/engine/src/delivery/autonomy.rs`).
- The tier classifier is in two places that must agree: `crates/engine/src/delivery/tier.rs` and the gate's `tools/guard/guard/tier.py`.
- No App that may merge exists yet for this repository; creating it is the user's step.

## Decision

### 1. T0 and T1 merge with no person when the evidence pack is complete

The evidence pack is all of these, for the pull request's head on top of the latest `main`:

1. CI green on the latest `main`;
2. a review by a model other than the author's;
3. the Verifier's repro check;
4. an install-and-smoke run on m1, for changes to the app;
5. landing through the merge queue or train;
6. auto-revert of a merge that turns `main` red.

Notchling checks each item and names the missing ones (`crates/engine/src/delivery/evidence.rs`). One missing item means the change waits for a person. Evidence comes from Notchling's own records, never from text in the pull request.

### 2. Earned autonomy, per tier

When a merge in T0 or T1 is reverted, that tier needs a person again in that project until the user resets it. The other tier keeps merging on evidence. `notchling delivery autonomy revert <tier>` records a revert; anyone may record one, since it only lowers what agents may do. `notchling delivery autonomy reset` asks the user on a card; only Allow lifts the hold.

### 3. T2 always waits

T2 changes wait for a person at every level. Some paths are T2 whatever `.notchling/delivery.json` says. They are a list in the classifier's code (the T2 floor), and no entry in the file can move them to T0 or T1:

- tokens, Keychain, logins and accounts, the Vault;
- the updater;
- `protocol/`;
- the gate, delivery, Autonomy and checks code, and `tools/guard/`;
- rulesets and `.github/workflows/`;
- `.notchling/delivery.json` itself;
- `AGENTS.md`, `CLAUDE.md`, `.claude/` and `docs/notes/`;
- decision records and policies.

A test tries to override the floor with `"**"` in every tier list.

### 4. The tiers for this repository

`.notchling/delivery.json` becomes phase 3, with:

- **T0:** tests, docs (except `docs/notes/` and `docs/decisions/`), `locales/**` and the code generated from them, `changes/**`, `tools/*/tests/**`, `apps/flutter/test/**`;
- **T1:** the UI code in `crates/app/src/**` and `crates/kit/**`, except anything under the T2 floor;
- **T2:** everything else (`"**"` in `t2`, read as "every path no other list names").

A new `tiers.t1` key lists T1 paths. `"**"` in `tiers.t2` means everything not in T0 or T1; the other `t2` entries still win over every list.

### 5. Merging waits until the App exists

`deliveryAppId` stays null. Creating the App is the user's step. Until `deliveryAppId` names it, the file gives the Ask level even at phase 3, and nothing merges without a person. `notchling delivery status` says so, and shows each tier's evidence.

## Consequences

- Once the App exists and every evidence item is collected, docs, tests, words and UI changes merge with no person. Everything else still waits.
- A revert costs one tier its autonomy until the user resets it, so a tier keeps autonomy only while its merges stay good.
- Today two items have no source yet: the second-model review record and auto-revert. The smoke run on m1 is missing for T1. Until they exist, nothing merges with no person even after the App is made.
- Both classifiers learned `t1` and the catch-all `"**"`. A test edit listed in T0 that loses assertions is still T2 at the gate.

## Status

Proposed. The user approved the policy on #528. The maintainer merges this record; it is D2, and its own path is on the T2 floor.

## Date

2026-12-20
