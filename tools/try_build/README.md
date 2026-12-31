# Try a build before it is installed

```sh
tools/try-build.sh                          # makes a debug build and tries every case
tools/try-build.sh --build <folder>         # tries the notchling program in that folder
tools/try-build.sh --case upgrade --json    # one case, and one JSON object at the end
tools/try-build.sh --list                   # what each case checks, and which use a stand-in
```

The exit code is 0 when every case passed, 1 when one failed, 2 when nothing was started, 3 when a case was skipped (`--allow-skipped` makes that 0, as long as one passed), 130 after Ctrl-C. A `skipped` case was not tried, as Claude Code is not on this Mac or the case needs macOS; its line says which, and the last line names it.

Every case gets a home of its own under `/tmp` (`NOTCHLING_TRY_TEMP` names another place), a copy of the program, a daemon, and a fake model on a local port. Claude Code is the real one with a made-up key. Codex and Antigravity are stand-ins (`stand_ins/`). `security`, `ssh`, `gh`, `osascript` and `open` do nothing there. A folder in the real home and the installed app are refused. What a killed run left behind, programs and folders, goes when the next run starts.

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
    job.once("WAKEUP")
```

- `at` is a `World` (`world.py`): `start`, `restart(crash=True)`, `call(op, args)`, `rows`, `outbox`, `wait`, `check`. `claude.py` has the sessions, `tools.py` the stand-ins and the Notchling Agent endpoint. `SECONDS` gives a case more than 100 s.
- Count only after a pause: `job.once(text)` waits for the message, for the empty list of waiting ones, then `SETTLE` seconds, and wants it exactly once.
- A message with `SLOWTURN` holds the turn until `at.model().release()`, or `tools.let_go(at)` for a stand-in.
- Check that what the case needs did happen (the session ran, the command had not run yet), so that it can't pass on nothing. Put the fault back, see `FAILED` with the right reason, take it out.
