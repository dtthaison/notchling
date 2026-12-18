## `update_ops.rs`

Notchling's own update: find a newer release, download and verify it in the background, and install it in one
click. No switch. Reading and downloading need no yes; an agent's install asks on one Inbox card of kind
`app_update` (daemon-applied) that names the version now and the new one. The app's own install (the Update
button) is the user's click, so an app-tier caller installs without a card. Additive: an older daemon answers
these as unknown ops.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `update.status` | agent read | `{}` | `{current, phase, held, canInstall}` |
| `update.check` | agent acts | `{}` | the same as `update.status` |
| `update.download` | agent acts | `{wait?: bool}` | the same as `update.status`; without `wait` the download runs in the background |
| `update.install` | agent acts | `{consent?: {reason, expiresInMs, key, retryOf}, dryRun?}` | agent: the card (`{state, request}`); app: `{state: "installing", held, status}` |

`phase` is `engine::app_update::Phase` with tag `state`: `idle`, `available {version}`, `downloading {version}`,
`ready {version, path}`, `installing {from, to}`, `failed {version, stage, why}`. `held` counts the queued
messages an install waits for; the install starts once it is 0, or fails after 10 minutes.

A download fetches `SHA256SUMS`, `manifest.json` and `Notchling-<v>.zip` from the release, checks the zip and the
manifest against `SHA256SUMS`, unzips into `<data>/updates/<v>/` and checks `Info.plist`'s version; a bad
download is deleted. The install writes the swap plan to `<data>/updates/<v>/plan.json` and starts
`notchling update apply --plan <file>` from a copy of the binary in a temp folder (never from inside the bundle
it replaces). The plan names the pids to stop: the daemon's own and the last app-tier caller's of an `update.*`
op; the helper signals only those pids (`/bin/kill`), never a process by name, so `notchling` commands, hooks and
delegate jobs keep running. The helper re-signs with the installed app's developer identity when it has one, stops the app and
the daemon, moves the old bundle aside, moves the new one in, registers it with Launch Services, opens it and
waits up to 60 s for the new daemon; if it doesn't answer, it puts the old bundle back. It writes the outcome to
`outcome.json` beside the plan.
