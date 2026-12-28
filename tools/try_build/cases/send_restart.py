from claude import Claude

NAME = "send-while-restarting"
ISSUE = "#617, #731"
SEES = "a message sent just before Notchling restarts arrives, and only once"
CHECKS = "a message saved right before the daemon is killed is typed once by the next daemon"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    ran = at.path("log", "ran")
    at.send(session, "! echo ran >> %s" % ran)
    at.restart(crash=True)
    at.wait("the command to run", lambda: count(ran), 60)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 60)
    at.pause(4)
    at.check(count(ran) == 1, "the command ran %d times" % count(ran))
    at.send(session, "AFTERWARDS hello")
    at.wait("the next message in the conversation", lambda: job.typed("AFTERWARDS"), 60)


def count(path):
    try:
        with open(path) as lines:
            return len(lines.readlines())
    except OSError:
        return 0
