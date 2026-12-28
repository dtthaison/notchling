# Try a build before it is installed

```sh
tools/try-build.sh                          # makes a debug build and tries every case
tools/try-build.sh --build <folder>         # tries the notchling program in that folder
tools/try-build.sh --case upgrade --json    # one case, and one JSON object at the end
tools/try-build.sh --list                   # what each case checks, and which use a stand-in
```

The exit code is 0 when no case failed and at least one passed, 1 when one failed, 2 when nothing was started, 130 after Ctrl-C. A `skipped` case was not tried: Claude Code is not on this Mac, or the run was stopped.

Every case gets a home of its own under `/tmp` (`NOTCHLING_TRY_TEMP` names another place), a copy of the program, a daemon, and a fake model on a local port. Claude Code is the real one with a made-up key. Codex and Antigravity are stand-ins (`stand_ins/`). `security`, `ssh`, `gh`, `osascript` and `open` do nothing there. A folder in the real home and the installed app are refused.

## Add a case

A fault a user reported gets a case. Put one file in `cases/`:

```python
from claude import Claude

NAME = "send-rested"
ISSUE = "#543"
SEES = "what a user sees when it works"
CHECKS = "what this case looks at"
STAND_INS = ()

def run(at):
    job = Claude(at).job().rested()
    at.start()
    at.send(job.id(), "WAKEUP now")
    at.wait("the message in the conversation", lambda: job.typed("WAKEUP"), 60)
    at.check(job.typed("WAKEUP") == 1, "the message arrived twice")
```

- `at` is a `World` (`world.py`): `start`, `restart(crash=True)`, `call(op, args)`, `rows`, `outbox`, `wait`, `check`. `claude.py` has the sessions, `tools.py` the stand-ins and the Notchling Agent endpoint. `SECONDS` gives a case more than 100 s.
- A message with `SLOWTURN` holds the turn until `at.model().release()`, or `tools.let_go(at)` for a stand-in.
- Put the fault back, see `FAILED` with the right reason, take it out. A case that never failed proves nothing.
