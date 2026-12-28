from claude import Claude

NAME = "stop-while-typed"
ISSUE = "#731"
SEES = "Stop while a message is being typed stops the session, and the message is kept"
CHECKS = "after Stop the message is kept as stopped and not typed; Resume types it once"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    at.send(session, "TYPEDNOW hello")
    at.pause(0.4)
    at.call("session.stop", {"id": session})
    at.wait("the message to be kept as stopped", lambda: [m["state"] for m in at.outbox()] == ["stopped"], 30)
    at.check(not job.process(), "the session still runs after Stop")
    at.check(job.typed("TYPEDNOW") == 0, "the message was typed though the session was stopped")
    kept = at.outbox()[0]
    at.call("outbox.resend", {"id": kept["id"], "resume": True, "clear_box": True})
    at.wait("the message after Resume", lambda: job.typed("TYPEDNOW"), 40)
    at.wait("the list of waiting messages to empty", lambda: not at.outbox(), 40)
    at.check(job.typed("TYPEDNOW") == 1, "the message was typed %d times" % job.typed("TYPEDNOW"))
