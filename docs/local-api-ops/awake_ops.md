## `awake_ops.rs`

What the menu bar cup shows: whether the daemon holds the Mac's power assertion now. App tier, read only,
no switch, `OpSpec::APP_QUIET` (a success is not written to `audit.jsonl`; the app asks once on each connect).
Additive: an older daemon answers it as an unknown op, and the app then shows the cup empty.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `awake.state` | app | `{}` | `{holding: "system" \| "display" \| null}` |

The daemon holds the assertion only while an app is attached (`awake_loop.rs`), so the reply is `null` with no
app, and for the first tick (2 s at most) after one attaches. Each change of the hold is an event on topic
`settings` (which agent-tier clients may follow too, like the other settings events): `awake.changed {holding}`
(taken, swapped between `system` and `display`, let go), sent only when the hold changes and never for a refused one. `engine::awake::state_json` and `holding_in` are the one
form of the reply and the event.

`wake_loop.rs` (continue agents after sleep, setting `continueAfterSleep`, and after a network drop, setting
`continueAfterNetworkLoss`) has no op: it types into a cut-off job through the same path as `session.reply` and so only while `acting` is on and an app is attached.

`restart_turns.rs` (continue agents after a restart, setting `continueAfterRestart`) has no op either: the daemon keeps
the turns it runs itself in `turns-running.json` and, once started again within 30 minutes, puts a message in the
Outbox of each one it cut off. Off: nothing is sent and the list is dropped.
