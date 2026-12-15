## `switch_asks.rs`

Switch requests ([design](../superpowers/specs/2026-11-21-agents-first-design.md), Phase 3). An agent asks for one of the eight switches to be turned on; the request is a `switch` consent request, answered on the Mac only (a phone may Deny, never Allow) and applied by the Mac's app. No tier turns a switch on through a request by itself: the daemon only opens and checks the request. When the user presses Allow, the app calls its own op with the request's id, `settings.set_acting {on: true, consentId}`, `bridge.set {on: true, consentId}` or `settings.set_switch {switch, on: true, consentId}`, and the daemon checks the id is waiting, for that same switch, unused and sent by the app that said hello, then uses it and runs the op in one step. The `switch.changed` event says cause `agent_request`. A yes lasts for this run: every switch is still off at every start, and a restart withdraws a yes that was `applying`. If the switch was turned on in the meantime, the yes is withdrawn, not applied.

On a cluster Worker (`switch_worker.rs`) with no app attached, the request never shows a card there and never turns a switch on by itself. For `acting`, the bridge or `install`, while the Worker reaches the home, the request opens on the Worker and its Inbox item reaches the home through the mirror; the home's Allow (from the Mac, never a phone) is forwarded to the Worker and moves the row to `applying`, and the home's app sets the switch with `cluster.member.set {node, desired, consentId}`. The mirror drops an item's `open`, so a switch request's item carries the switch's name in its own optional field `switch` (kept by the mirror only for `acting`, `bridge` and `install`); the app takes the node and the request's id from the qualified item id (`<node>/consent:<id>:<ms>`), reads the member's `desired` from `cluster.status`, turns that one switch on in it, and calls `cluster.member.set` only after `inbox.answer` reports the item answered. Deny never calls it. The Worker applies `desired` as it always does and marks the row `applied` once the switch is on, or `withdrawn` 5 minutes after the yes. With the home unreachable, or for `accounts`, `vault` and `cluster`, which the cluster never sets, the request is refused at open with `forbidden` reason `no_app`, "Open Notchling on «node» to allow this." A Worker with an app attached asks on its own app as a Mac does. `switch.off` acts on the Worker itself.

Turning a switch off needs no yes. `switch.off` turns it off, records `switch.changed` with cause `agent_request`, and raises an Inbox notice ("Claude Code turned off the cluster") with Turn On, which the Mac's app may press; a phone's Turn On is not taken.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `switch.request` | agent, acts | `{switch: "acting" \| "bridge" \| "accounts" \| "vault" \| "install" \| "cluster", on: true, dryRun?, consent?: {reason?, expiresInMs?, key?}}` | `{state: "waiting", request}`; a dry run replies `{dryRun: true, op, would: "ask", change, request, error: null}` |
| `switch.off` | agent, acts | `{switch}` | `{switch, on: false, changed}`; `changed` is false when it was already off |

Errors:

- `bad_request` with the usage text for an unknown switch or `on` other than `true`; `bad_request` reason `already_on`, "It is already on.", for a switch that is on, on the request and on the app's use of it.
- `forbidden` reason `no_app` on a Worker with no app attached, as above.
- `forbidden` reason `app_only` when anything but the Notchling app sends `consentId`, an agent included, even with a valid id; `needs_consent` when the id is used, closed, or for another switch.
- The rest as `consent_ops.rs` lists for the op that opens a request (limits, `key_reused`, `bad_value`).

The `notchling` commands (`switch_cli.rs`): `notchling switch on <name>` with the common flags (`--reason`, `--wait` or `--no-wait`, `--timeout`, `--expires-in`, `--key`, `--dry-run`, `--json`) opens a request and waits for it, exiting by the request's state as `notchling consent` does; `notchling switch off <name> [--json]` exits 0 once the switch is off.
