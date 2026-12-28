import json
import time
import uuid

import world
from claude import Claude

NAME = "many-finished"
ISSUE = "#510, #708"
SEES = "with 2,000 finished sessions the list opens at once with all of them, and a message arrives"
CHECKS = "every look takes under 3 s and has every row; a client with short lines gets the live session and the newest"
STAND_INS = ()
SECONDS = 125

FINISHED = 2000
FEWEST = 1000
LONGEST = 3.0
READY = 40
LAST_WORDS = "The change is made and every test passes. " * 8


def run(at):
    job = Claude(at).job().rested()
    for number in range(FINISHED):
        finished(at, job.state(), number)
    at.start()
    at.wait("the first whole list", lambda: whole(at, job), READY, 0.05)
    session = job.id()
    small = at.connect(longest=None)
    for _ in range(3):
        rows = timed(at.link, "the list")
        at.check(len(rows) == FINISHED + 1, "the list has %d rows, not all %d" % (len(rows), FINISHED + 1))
        at.check(any(row["id"] == session for row in rows), "the live session is not in the list")
        rows = timed(small, "the list for a client with short lines")
        at.check(any(row["id"] == session for row in rows), "a client with short lines does not get the live session")
        kept = sorted(int(row["name"].split()[1]) for row in rows if row["name"].startswith("Finished "))
        at.check(len(kept) >= FEWEST, "a client with short lines gets only %d finished sessions" % len(kept))
        at.check(kept == list(range(len(kept))), "a client with short lines does not get the newest finished sessions")
    small.close()
    at.send(session, "AMONGMANY hello")
    job.once("AMONGMANY", 40)


def whole(at, job):
    rows = at.rows()
    at.check(at.link.partial or any(job.short in row["id"] for row in rows), "a list without the live session says it is whole")
    return not at.link.partial


def timed(link, what):
    before = time.time()
    rows = link.call("sessions.list")
    took = time.time() - before
    if took >= LONGEST:
        raise world.Failed("%s took %.1f s" % (what, took))
    return rows


def finished(at, like, number):
    session = str(uuid.uuid4())
    path = at.path("claude/projects/-made-up", session + ".jsonl")
    ended = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() - 600 - number))
    state = dict(like, state="done", sessionId=session, resumeSessionId=session, daemonShort=session[:8])
    state.update(detail=LAST_WORDS, output={"result": LAST_WORDS})
    state.update(name="Finished %d" % number, linkScanPath=path, createdAt=ended, updatedAt=ended, firstTerminalAt=ended)
    world.write_json(at.path("claude/jobs", session[:8], "state.json"), state)
    said = {"type": "user", "sessionId": session, "timestamp": ended, "cwd": at.work, "uuid": session}
    world.write_json(path, dict(said, message={"role": "user", "content": "Job %d" % number}))
    with open(path, "a") as lines:
        answer = {"role": "assistant", "content": [{"type": "text", "text": "Done."}]}
        lines.write("\n" + json.dumps(dict(said, type="assistant", message=answer)) + "\n")
