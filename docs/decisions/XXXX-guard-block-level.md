# XXXX: Opt-in blocking for the Cost Profile guard

## Context

In issue #80, Claude Code launched a `[judge]` helper on Fable. The model rule treated Fable and Opus alike, so the judge exemption also applied to Fable. The guard only recorded findings.

## Decision

Fable requires `[hardest]` or an `up:` reason inside brackets. The existing Opus exemptions still apply. `costGuard` defaults to `log`, with `block` and `off` available through the app-tier Cost Profile API. At `block`, the hook denies calls with a `block` finding and returns a short reason to Claude Code.

## Consequences

Existing setups keep logging by default. Both active levels record findings for the cost report. A denied spawn consumes no builder slot. The hook still exits quietly on failure or deadline and reads its policy locally.

## Status

Proposed. Builds on [the Cost Profile decision](XXXX-cost-profile.md).

## Date

2026-12-02
