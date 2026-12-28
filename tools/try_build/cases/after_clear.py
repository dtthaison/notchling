from claude import Claude

NAME = "after-clear"
ISSUE = "#617"
SEES = "after /clear the same row takes the next message"
CHECKS = "/clear starts a new conversation, and a message to the row lands in it exactly once"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    before = job.conversations()
    at.send(session, "/clear")
    at.wait("the new conversation", lambda: job.conversations() - before or job.state().get("resumeSessionId") not in before, 40)
    at.wait("/clear to leave the list of waiting messages", lambda: not at.outbox(), 30)
    at.send(job.id(), "AFTERCLEAR hello")
    at.wait("the message in the conversation", lambda: job.typed("AFTERCLEAR"), 60)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 40)
    holders = [name for name in job.conversations() if job.typed("AFTERCLEAR", name)]
    at.check(job.typed("AFTERCLEAR") == 1, "the message is in the conversation %d times" % job.typed("AFTERCLEAR"))
    at.check(not set(holders) & before, "the message went into the conversation from before /clear")
