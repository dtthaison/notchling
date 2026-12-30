from claude import Claude
from world import Failed

NAME = "stop-while-typed"
ISSUE = "#731"
SEES = "Stop while a message is being typed stops the session, and the message is kept"
CHECKS = "the session runs and typing has begun; after Stop the message is kept as stopped and not typed; Resume types it once; a message that got in before Stop is there once and not kept"
STAND_INS = ()

TRIES = 3


def run(at):
    claude = Claude(at)
    job = claude.job().rested()
    at.start()
    for number in range(TRIES):
        if number:
            job = claude.job().rested()
        if kept(at, job, "TYPEDNOW%d" % number):
            return
    raise Failed("the message got in before Stop in all %d tries" % TRIES)


def kept(at, job, word):
    session = job.id()
    at.check(job.process(), "the session did not run before Stop")

    def states():
        return [m["state"] for m in at.outbox(session)]

    def got_in():
        return not states() and job.typed(word) == 1

    at.send(session, "%s hello" % word)
    at.wait("Notchling to begin typing", lambda: job.typing() or got_in(), 20, 0.05)
    if got_in():
        return False
    at.call("session.stop", {"id": session})
    at.wait("the message to be kept as stopped", lambda: states() == ["stopped"] or got_in(), 30)
    at.check(not job.process(), "the session still runs after Stop")
    if got_in():
        return False
    at.check(job.typed(word) == 0, "the message was typed though it is kept as stopped")
    message = at.outbox(session)[0]
    at.call("outbox.resend", {"id": message["id"], "resume": True, "clear_box": True})
    job.once(word, 40)
    return True
