# XXXX: Add a machine to the cluster from an agent, with one Allow per plan

## Context

Adding a machine to the cluster could only be done by hand in the app: turn the `cluster` switch on, open Machines, press Join Cluster and approve each Fix. An agent could not do any of it. `machines.request` refuses the join step (`join` is user-only, pointing at the cluster family), `cluster.invite` is app-only and needs a node id, and join tokens never reach the CLI or an agent (lane E, decision `XXXX-ssh-join`).

Issue 274 asks for `notchling cluster add <machine>` and the agent-tier op `cluster.add`, which run the whole Join flow inside the daemon after one Allow on one card that shows the plan.

## Decision

- `cluster.add {machine}` opens one `machine` card (action `cluster_add`). The card shows the machine's user, every step the machine still needs, among them the join, each with the commands it runs, and the administrator access the plan needs.
- One Allow runs the whole plan through the existing `machines.apply` path, inside the daemon, with the engine's own step runner. A plan that changed since the card is `stale` and runs nothing, so a step outside the plan asks again.
- The join token is still made by the daemon (`cluster.invite` inside the engine's `ClusterTokens`) and sent to the new machine on ssh's stdin. It never reaches the CLI, an agent, a card or a log. The user-only rule for the join step stays for `machines.request`, `machines.fix` and `machines.setup`: only `cluster.add` may plan it.
- Steps that stay the user's: a Vault login or token step, a Tailscale sign-in, a new host key, turning Cluster Node on for a machine, promoting a machine to master, moving the home.
- `cluster.add` needs the `machines` switch and the `cluster` switch; with either off it names the switch to turn on and opens nothing. The daemon's switches stay off at every start.
- `cluster.add.status` and `notchling cluster add status` read the run: the card state and each planned step's last result.

## Consequences

- It amends `XXXX-ssh-join`: "join tokens and invites never reach an agent" stays true, but "joins need the maintainer's Allow in the Inbox" becomes one Allow per plan, which includes the join step, for an agent as for the app.
- The agent-tier ops now run ssh for node steps after consent, as `machines.fix` already did for other steps.
- Left for later slices: adding a machine from `user@host` in the same plan (today `machines add` is its own card, and Cluster Node is turned on in the app), keeping the nodes current when the Mac updates, rejoin and removal of members that stay offline, suggesting machines that are not in the cluster, periodic health, the Settings switch, and the Cluster sheet and phone surfaces.

## Status

Proposed; the maintainer approves it before it merges. The number is a placeholder, assigned at merge.

## Date

2026-12-08
