# notchlingd-bots: notes for agents

`notchling-notchlingd-bots` holds the daemon's bots, Checks, delivery, outputs, release, work and GitHub areas.

## Why the code is this way

The code carries no comments (see [AGENTS.md](../../AGENTS.md)). What a change could break without knowing it, by file:

- `src/checks/ops.rs`: `checks.scan` and `checks.scorecard` are agent reads that keep the last scorecard per folder in memory only (64 at most) until phase 1 adds the `checks_*` tables; the path must be absolute and is canonicalized so one folder has one card. A scan of a large repository takes well under a second, so it answers in the call rather than through an event.
