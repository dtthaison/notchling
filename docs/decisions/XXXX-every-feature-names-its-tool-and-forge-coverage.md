# XXXX: Every feature names its coverage for each tool and forge, and none is favored

## Context

Notchling follows four AI tools: Claude Code, Codex, Antigravity and Notchling Agent. [0016](0016-provider-interface-in-the-engine.md) gave each tool one interface in the engine, and the [capability contract](XXXX-provider-capability-contract.md) made every tool declare every capability. Both describe what exists. Neither says how a new feature must be built, so features kept arriving for Claude Code alone and got a Gap row afterwards, or no row at all.

An audit on 2026-12-16 (issue #476) found:

- Gate on Stop held only Claude Code's turn; Codex and Antigravity had an optional after-turn path and Notchling Agent had none, although its loop is Notchling's own. #472 fixed that with one engine gate and an adapter per tool.
- About 450 `Tool::` branches in the app and 215 in the daemon. The traits [0016](0016-provider-interface-in-the-engine.md) designed were never built for most of them.
- Unknown rows were treated as Claude Code (`Tool::of_row` falls back to it).
- Accounts and limits for Claude Code are a separate stack from Codex's and Antigravity's.
- Cluster and the model catalog cover Claude Code only, and Notchling Agent can't be a delegate target.
- Seven GitHub clients and no forge interface, so the bots, the merge train, issue artifacts and pull requests can't work on another forge.

The maintainer said: Notchling must cover every provider and favor none. This record makes that the rule for new work.

## Decision

- **A feature is an engine capability with an adapter per tool.** Its logic lives once, in the engine or the daemon; each tool's part is an adapter behind that capability. A branch on a tool's name belongs in its adapter, not in the feature.
- **Every new feature names its coverage before it is built.** Its design, issue or pull request lists each tool (Claude Code, Codex, Antigravity, Notchling Agent) and, when it talks to a code host, each forge, with one state from the capability contract (Native, Fallback, Not applicable, Gap) and a reason. A Gap names the issue that closes it.
- **The contract carries it.** A new capability gets a row in every tool's `support.rs` in the same pull request, as `turn.gate` did in #472.
- **No default tool.** An unknown tool or row is unknown, never Claude Code.
- **Forges go through one interface.** GitHub is one forge adapter. New code calls the forge interface, not a GitHub client directly; the existing clients move behind it (#476).
- **Guards enforce it** (#476), each with a baseline that only shrinks:
  - `GUARD-FEATURE-COVERAGE`: a new capability without a row for every tool fails.
  - `GUARD-TOOL-BRANCH`: a new branch on a tool's name outside `contract/`, the adapters and the tool's own folder fails.
  - `GUARD-FORGE`: a new direct GitHub call outside the GitHub forge adapter fails.
- **Each surface counts.** The coverage list covers the surfaces a feature appears on (the notch, Chat, the menu bar, the phone, the command line and the agent-tier op) as well as the tools.

## Consequences

- A Claude-only feature can still ship, but only with a written Gap for each other tool and an issue to close it. The matrix shows it.
- Work that was planned per tool is now planned per capability: #476 lists the lanes (routing, accounts stack, catalog, delegate target, cluster, forge interface, guards).
- The "one conversation, any provider" design (#476) builds on this record: its threads, switching and mentions are engine capabilities with an adapter per tool.
- The guards start with today's branches in their baselines, so existing code is not blocked; new code is.

## Status

Proposed. The maintainer settles the record by merging it.

## Date

2026-12-16
