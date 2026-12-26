## `update_ops.rs`

Notchling's own update: find a newer release, download and verify it in the background, and install it in one
click. No switch. Reading and downloading need no yes; an agent's install asks on one Inbox card of kind
`app_update` (daemon-applied) that names the version now and the new one. The app's own install (the Update
button) is the user's click, so an app-tier caller installs without a card. Additive: an older daemon answers
these as unknown ops.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `update.status` | agent read | `{}` | `{current, phase, held, canInstall, running: {pauses: [session], jobs, shells?: [session]}}` |
| `update.check` | agent acts | `{}` | the same as `update.status` |
| `update.download` | agent acts | `{wait?: bool}` | the same as `update.status`; without `wait` the download runs in the background |
| `update.install` | agent acts | `{consent?: {reason, expiresInMs, key, retryOf}, dryRun?}` | agent: the card (`{state, request}`); app: `{state: "installing", held, status}` |
| `update.redeem` | agent acts (internal) | `{token}` | `update.status` plus `releaseTeam` (the Team ID the release manifest names, or null); refused unless an install is running and the token is the one it issued, which it burns |

`running` says what an install would do to the work that runs now: `pauses` are the sessions whose turn the restart
cuts off (they go on by themselves after it, setting `continueAfterRestart`), `jobs` counts delegated Claude Code
jobs, which keep running. The card and the Update button's tooltip say the same.

Only a release build running from `/Applications/Notchling.app` can install (`canInstall`). An approved install
issues a one-use random token and writes it only into the plan; the helper presents it with `update.redeem` before
it touches anything and checks the staged app against the `releaseTeam` the daemon returns, never the plan's copy. The daemon re-checks `manifest.json` against `SHA256SUMS` and `ready.json` before it writes the plan, and refuses the install if any of them can't be read or don't agree. The helper reads plans only from `<data>/updates/<v>/plan.json` naming the canonical paths. Before
stopping anything it checks that `/Applications` is writable and on the download's volume, that the download
passes `codesign --verify --deep --strict` and carries the installed app's Team ID, and that `held` is still 0
(`null` when the outbox can't be read, which never counts as 0). Only queued, waiting, sending, in-queue and
unsure messages count. Pids are signalled only while `ps` shows them running from inside the installed bundle with the start
time (`ps -o lstart=`) the plan recorded; a failed signal to a live process is an error. At start a release
daemon recovers a left-over old copy (`/Applications/.Notchling.app.<v>.old`) unless an updater is still
running (a plan under an hour old with no outcome): it moves back when the installed app is missing and is
deleted beside a healthy one. A failed or refused install shows its reason in the Update button's tooltip
and in About, and the button tries again. A rollback stops the new bundle's processes by path. The new daemon
counts as up only when `update.status` reports the new version. The daemon watches `outcome.json` and leaves
`installing` with the reason; at start it shows a failed outcome left behind. One download at a time:
`<data>/updates/.download.lock`; the app asks the daemon to download and shows the daemon's phase. A zip is
listed with `zipinfo` first (no `..` or absolute names), unpacked into an empty folder, and refused when a link
leaves it, the unpacked size passes 2 GiB, or `Notchling.app` isn't a real folder.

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
