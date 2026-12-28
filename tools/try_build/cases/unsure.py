import signal

from claude import Claude

NAME = "unsure-message"
ISSUE = "#723, #731, #734"
SEES = "Retry, Take Back and Remove work on a message that may be lost"
CHECKS = "sessions are killed with a message waiting; each button does its work and nothing arrives twice"
STAND_INS = ()
SECONDS = 130


def run(at):
    claude = Claude(at)
    jobs = [claude.job("say hi %d" % n) for n in range(3)]
    for job in jobs:
        job.rested()
    at.start()
    ids = [job.id() for job in jobs]
    for n, session in enumerate(ids):
        at.send(session, "SLOWTURN %d" % n)
    at.wait("a turn in every session", lambda: at.model().holding == 3)
    for n, session in enumerate(ids):
        at.send(session, "LOST%d please" % n)
    at.wait("the messages to be handed over", lambda: states(at) == ["in_queue"] * 3)
    killed = at.keeper.signal([job.process() for job in jobs], signal.SIGKILL)
    at.check(len(killed) == 3, "only %d of the 3 sessions could be killed" % len(killed))
    at.model().release()
    at.wait("the messages to be marked unsure", lambda: states(at) == ["unsure"] * 3, 50)

    retried, taken, removed = [at.outbox(session)[0] for session in ids]
    at.call("outbox.remove", {"id": removed["id"], "from": removed["text"]})
    at.check(not at.outbox(ids[2]), "Remove left the message in the list")
    at.call("outbox.resend", {"id": taken["id"]})
    back = at.call("session.take_back", {"id": ids[1]})
    at.check(back.get("taken"), "Take Back took nothing back: %s" % back)
    at.call("outbox.resend", {"id": retried["id"]})
    jobs[0].once("LOST0", 40)
    at.check(not at.outbox(), "a message still waits after Retry, Take Back, Remove")
    counts = [job.typed("LOST%d" % n) for n, job in enumerate(jobs)]
    at.check(counts == [1, 0, 0], "typed after Retry, Take Back, Remove: %s, not [1, 0, 0]" % counts)


def states(at):
    return [message["state"] for message in at.outbox()]
