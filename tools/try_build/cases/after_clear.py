from claude import SETTLE, Claude
from world import lines_in

NAME = "after-clear"
ISSUE = "#617"
SEES = "after /clear the same row takes the next messages, and Retry never runs a command a second time"
CHECKS = "Notchling is killed while a ! command runs after /clear; Retry finds that run and doesn't type it again"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    before = job.conversations()
    at.send(session, "/clear")
    at.wait("the new conversation", lambda: job.conversations() - before or job.state().get("resumeSessionId") not in before, 40)
    at.wait("/clear to leave the list of waiting messages", lambda: not at.outbox(), 30)

    ran = at.path("log", "ran")
    at.send(job.id(), "! echo ran >> %s; sleep 5" % ran)
    at.wait("the command to run", lambda: lines_in(ran), 40, 0.05)
    at.restart(crash=True)
    at.wait("the command to be marked unsure", lambda: [m["state"] for m in at.outbox()] == ["unsure"], 20, 0.1)
    at.call("outbox.resend", {"id": at.outbox()[0]["id"]})
    at.wait("Retry to settle the command", lambda: not at.outbox(), 40)
    at.pause(SETTLE)
    at.check(lines_in(ran) == 1, "the command ran %d times after Retry" % lines_in(ran))

    at.send(job.id(), "AFTERCLEAR hello")
    job.once("AFTERCLEAR")
    holders = {name for name in job.conversations() if job.typed("AFTERCLEAR", name)}
    at.check(not holders & before, "the message went into the conversation from before /clear")
