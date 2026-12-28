import json
import time
import uuid

import world
from claude import Claude

NAME = "many-finished"
ISSUE = "#510, #708"
SEES = "with 2,000 finished sessions the list opens at once, holds the live session, and a message arrives"
CHECKS = "the list answers in under 3 s with the live session in it, also for a client with short lines, and a message to that session arrives once"
STAND_INS = ()

FINISHED = 2000
LONGEST = 3.0
LAST_WORDS = "The change is made and every test passes. " * 8


def run(at):
    job = Claude(at).job().rested()
    for number in range(FINISHED):
        finished(at, job.state(), number)
    at.start()
    session = job.id()
    times = []
    for _ in range(3):
        before = time.time()
        rows = at.rows()
        times.append(time.time() - before)
        at.check(any(row["id"] == session for row in rows), "the live session is not in the list of %d" % len(rows))
    small = at.connect(longest=None)
    rows_of_small = small.call("sessions.list")
    small.close()
    at.check(any(row["id"] == session for row in rows_of_small), "a client with short lines does not get the live session")
    at.check(len(rows) > 100, "only %d of %d finished sessions are listed" % (len(rows) - 1, FINISHED))
    at.check(min(times) < LONGEST, "the list took %.1f s" % min(times))
    at.send(session, "AMONGMANY hello")
    at.wait("the message in the conversation", lambda: job.typed("AMONGMANY"), 40)
    at.wait("the list of waiting messages to empty", lambda: not at.outbox(), 40)
    at.check(job.typed("AMONGMANY") == 1, "the message was typed %d times" % job.typed("AMONGMANY"))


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
