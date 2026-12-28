from claude import Claude

NAME = "compact"
ISSUE = "#743"
SEES = "/compact shortens the conversation and the session goes on"
CHECKS = "/compact from Chat leaves a compaction mark, and the next message arrives once"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    at.send(session, "BEFOREIT hello")
    at.wait("a second turn to compact", lambda: job.typed("BEFOREIT") and job.answers() > 1, 40)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 40)
    at.call("session.command", {"id": session, "command": "/compact"})
    at.wait("the compaction in the conversation", job.compacted, 40)
    at.send(session, "AFTERIT hello")
    at.wait("the next message in the conversation", lambda: job.typed("AFTERIT"), 60)
    at.check(job.typed("AFTERIT") == 1, "the message is in the conversation %d times" % job.typed("AFTERIT"))
