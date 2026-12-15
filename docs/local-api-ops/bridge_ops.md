## `bridge_ops.rs`

Milestone 4's phone bridge in the daemon: the app-tier `bridge.*` ops over the engine's
[`Bridge`] (E5, TLS on the LAN port, the tunnel origin on loopback, the router).

The bridge is off at every start, whatever a file says: it binds no port and writes nothing
under the data folder (`AgentConsole`) until the app's `bridge.set {"on": true}` in this run
(decision 0007's note: files at rest are not a tier boundary). While the Swift app still runs
its own bridge it holds both ports, so turning this one on then fails with a busy port and says
so (decision 0011: one owner).
