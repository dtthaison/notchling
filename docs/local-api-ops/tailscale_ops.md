## `tailscale_ops.rs`

The one op that changes which Tailscale network this Mac is on. It is app tier only: an agent or the `notchling` command line gets `forbidden`, and the group checks the caller's tier again itself. The app sends it only from the Switch Network button, after a confirm that says the other network drops. Nothing switches by itself.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `tailscale.switch` | app | `{tailnet}` | `{switched, tailnet}`: `switched` is false when that network is already the active one |

`tailnet` is the Tailnet or Account column of `tailscale switch --list`. The daemon reads that list, finds the network, and runs `tailscale switch <id>` (the CLI is the Tailscale app's own, or `tailscale` on PATH). A network that isn't in the list is `bad_request`; a refusal by the CLI is `failed` with its first line.
