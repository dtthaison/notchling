# XXXX: Add a machine to the cluster by its address, Cluster Node included, on the same card

## Context

`cluster.add` joined only a machine already in Machines whose Cluster Node was on. A machine that was not yet added needed `machines.request add` on its own card, and turning Cluster Node on was left to the user in the app, so a join took several Allows and a trip to the app.

## Decision

- `cluster.add {address: "user@host", name?, sshKey?}` and `notchling cluster add <user@host>` open one `machine` card (action `cluster_add`, `late`) that adds the machine to Machines, turns Cluster Node on for it and lists every step the machine may need, then one Allow runs all of it. The name and address checks of `machines.request add` apply, and a generic name (an explicit one or one derived from the host) is refused as Machines refuses it.
- Cluster Node is a setting of the machine's entry in Machines on this Mac. A machine that is in Machines with Cluster Node off gets the setting turned on in the same plan, so `node_off` is no longer an error. This amends `XXXX-cluster-add-one-allow-per-plan`, which left it to the user.
- The steps depend on what the machine's check finds, and a machine not yet added cannot be checked before the Allow. The card lists every step the machine may need, each marked as run only if the check finds it needed. After the Allow the daemon adds the machine, checks it and plans; a planned step the card did not list, or an administrator need above the card's, is `stale` and runs nothing. The user-only steps (Vault logins, Tailscale sign-in, new host keys, promotion to master, moving the home) still refuse the plan.
- A machine added before a later step fails stays in Machines with Cluster Node on; the status shows which step failed and why, and a repeat `cluster add <name>` plans what is left.
- `cluster.add.status` reports each step as `done`, `waiting` or `failed` with the reason, and after the join a `health` line from `cluster.status` (reachable, version).

## Consequences

- Nothing about the join token changes: it stays inside the daemon.
- The machine's own daemon switches are off at every start (daemon.md) and this plan does not turn them on; the node steps install and start the headless node.
- Cluster status has no last-seen time per member, so the health line has none.

## Status

Proposed; the maintainer approves it before it merges. The number is a placeholder, assigned at merge.

## Date

2026-12-09
