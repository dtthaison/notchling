import fresh
from claude import Claude

NAME = "new-session-claude"
ISSUE = "#709"
SEES = "a new Claude Code session stays in the list and says Working before its first answer"
CHECKS = "the row is there at every look and is working until the answer comes; then the answer is in the conversation"
STAND_INS = ()


def run(at):
    Claude(at)
    at.start()
    job = at.call("session.new", {"folder": at.work})["jobId"]
    group = fresh.listed(at, job)
    at.wait("the new session in the list", group, 20, 0.1)
    at.send(at.row(job)["id"], "SLOWTURN hello")
    fresh.stays(at, group)
    at.model().release()
    fresh.answered(at, group, lambda: fresh.shown(at, job))
    at.check(at.model().saw("SLOWTURN hello"), "the message never reached the model")
