import fresh
import tools

NAME = "new-session-notchling-agent"
ISSUE = "#709"
SEES = "a new Notchling Agent session stays in the list and says Working before its first answer"
CHECKS = "the row is there at every look and is working until the answer comes; then the answer is in the conversation"
STAND_INS = ()


def run(at):
    tools.endpoint(at)
    at.start()
    new = {"tool": "notchling", "folder": at.work, "endpoint": "fake", "model": "fake-a", "mode": "ask"}
    session = at.call("session.new", new)["session"]
    group = fresh.listed(at, session)
    at.wait("the new session in the list", group, 10, 0.1)
    at.send(session, "SLOWTURN hello")
    fresh.stays(at, group)
    at.model().release()
    fresh.answered(at, group, lambda: fresh.shown(at, session))
    at.check(at.model().saw("SLOWTURN hello") == 1, "the message reached the model %d times" % at.model().saw("SLOWTURN hello"))
