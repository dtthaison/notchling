## `bridge_ops.rs`

Milestone 4's phone bridge in the daemon: the `bridge.*` ops over the engine's
[`Bridge`] (E5, TLS on the LAN port, the tunnel origin on loopback, the router).

The bridge is off at every start, whatever a file says: it binds no port and writes nothing
under the data folder (`AgentConsole`) until the app's `bridge.set {"on": true}` in this run
(decision 0007's note: files at rest are not a tier boundary). While the Swift app still runs
its own bridge it holds both ports, so turning this one on then fails with a busy port and says
so (decision 0011: one owner).

## Reads for agents (`bridge_reads.rs`)

`bridge.status`, `bridge.devices` and `bridge.tunnel.status` are agent-tier reads, open with no
card and no switch (`notchling bridge status|devices|tunnel [--json]`). The other bridge ops stay
the app's: `bridge.set` through `switch.request`, pairing and revoking never an agent's.

The app gets each reply whole. Any other caller gets a masked copy, built in `Ops::dispatch` by
`bridge_reads::shown` from an allowlist of keys, so a key the engine adds later never reaches an
agent until it is listed:

| Op | An agent gets | Never |
| --- | --- | --- |
| `bridge.status` | `state`, `port`, `tunnelPort`, `connections` | `fingerprint`, `error` |
| `bridge.devices` | per phone: `tag` (the first 8 hex digits of its id, lower case), `kind` (`ios`, `android` or `other`), `paired: true`, `paired_at`, `last_seen` | the name, the full id, the token or its hash, an address, a push id |
| `bridge.tunnel.status` | `enabled`, `configured`, `connected`, `last_connection`, `listening` | `hostname` |

The three stay quiet: a poll is not written to the Audit for the app or an agent. The `bridge`
topic stays app tier, since `bridge.changed` carries the full status.
