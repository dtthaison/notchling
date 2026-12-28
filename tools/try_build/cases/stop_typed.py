from claude import Claude

NAME = "stop-while-typed"
ISSUE = "#731"
SEES = "Stop while a message is being typed stops the session, and the message is kept"
CHECKS = "the session runs and typing has begun; after Stop the message is kept as stopped and not typed; Resume types it once"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    at.check(job.process(), "the session did not run before Stop")
    at.send(session, "TYPEDNOW hello")
    at.wait("Notchling to begin typing", lambda: job.typing(), 20, 0.05)
    at.check([m["state"] for m in at.outbox()] == ["sending"], "the message was not being sent at Stop: %s" % at.outbox())
    at.check(job.typed("TYPEDNOW") == 0, "the message was in the conversation before Stop could be tried")
    at.call("session.stop", {"id": session})
    at.wait("the message to be kept as stopped", lambda: [m["state"] for m in at.outbox()] == ["stopped"], 30)
    at.check(not job.process(), "the session still runs after Stop")
    at.check(job.typed("TYPEDNOW") == 0, "the message was typed though the session was stopped")
    kept = at.outbox()[0]
    at.call("outbox.resend", {"id": kept["id"], "resume": True, "clear_box": True})
    job.once("TYPEDNOW", 40)
