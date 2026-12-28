from claude import Claude

NAME = "send-working"
ISSUE = "#731"
SEES = "a message sent while the session works is read after the turn"
CHECKS = "the message waits, then is in the conversation exactly once, and leaves the list of waiting ones"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    at.send(session, "SLOWTURN please")
    at.wait("the turn to be held at the model", lambda: at.model().holding, 30)
    at.send(session, "WHILEBUSY one")
    at.wait("the message to be taken", lambda: at.outbox() or job.typed("WHILEBUSY"), 10)
    at.pause(4)
    at.check(at.model().saw("WHILEBUSY") == 0, "the message reached the model before the turn ended")
    at.model().release()
    at.wait("the message in the conversation", lambda: job.typed("WHILEBUSY"), 40)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 40)
    at.check(job.typed("WHILEBUSY") == 1, "the message is in the conversation %d times" % job.typed("WHILEBUSY"))
