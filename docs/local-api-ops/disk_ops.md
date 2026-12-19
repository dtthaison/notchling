## `disk.status`

Free space on the volume that holds the data folder, and the two thresholds of the disk guard (#532). Agent tier, read only, no switch. `notchling disk status [--json]` prints it.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `disk.status` | agent | `{}` | `{path, free, total, freeGb, totalGb, writeMinFreeGb, warnFreeGb, blocksWrite, warns}`; sizes in bytes, the `Gb` fields in whole GB; `free`, `total`, their GB and the two flags are `null` when the volume cannot be read. `blocksWrite` is true under `diskMinFreeForWriteGb` (then `notchling delegate --write` refuses with exit 7, `busy`, `retryAfterMs` ten minutes) and `warns` under `diskWarnFreeGb` (then the daemon raises one Inbox notice, `disk-low:`, that stays on this machine). |
