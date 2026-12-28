from claude import Claude

NAME = "send-rested"
ISSUE = "#543, #713"
SEES = "a message to a session that ended long ago wakes it and is answered"
CHECKS = "the ended session starts again, reads the message once and answers it"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    job.end()
    at.start()
    session = job.id()
    answers = job.answers()
    at.send(session, "WAKEUP now")
    at.wait("the message in the conversation", lambda: job.typed("WAKEUP"), 60)
    at.wait("the answer", lambda: job.answers() > answers, 30)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 40)
    at.check(job.typed("WAKEUP") == 1, "the message is in the conversation %d times" % job.typed("WAKEUP"))
