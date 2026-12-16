## `hook_ops.rs`

The hook's side of [`ActingOps`]: `hook.request`, and who may make it.

The hook is who its process is. Its pid comes from the socket's peer credentials
([`Caller::pid`]), never from its arguments, and that process must descend from the Claude Code
process whose `sessions/<pid>.json` (in the main config folder or a lane's) holds the event's
`session_id`: the parent pids are walked with `proc_pidinfo` on macOS and `/proc/<pid>/stat` on
Linux ([`crate::hook::parent_pid`]). Anything else is `forbidden`, and `notchling hook` passes
on it. An agent inside that same session still descends from it; what this stops is a process
answering for a session it doesn't belong to, and a pid it names for itself.

`notchling hook --fence` is a second form with no op behind it: it asks no daemon and opens no socket. It reads the session
id from the event, reads `<data dir>/cluster/fence.json` and passes (prints nothing, exit 0), waits up to 20 s, or prints a
`PreToolUse` deny with the reason. No file passes; a file that exists but can't be read, or a session whose lease ran out
on this boot, waits and then denies. It is the sixth hook slot `install.apply` writes. Nothing writes `fence.json` yet, so it
always passes today.
