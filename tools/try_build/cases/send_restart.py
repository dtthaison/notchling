from claude import SETTLE, Claude
from world import lines_in

NAME = "send-while-restarting"
ISSUE = "#617, #731"
SEES = "a message sent just before Notchling restarts arrives, and only once"
CHECKS = "a command saved right before the daemon is killed has not run by then; the next daemon runs it, once"
STAND_INS = ()


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    ran = at.path("log", "ran")
    at.send(session, "! echo ran >> %s" % ran)
    at.halt(crash=True)
    at.pause(2)
    at.check(not lines_in(ran), "the command ran before the daemon was killed, so the next daemon was not tried")
    at.start()
    at.wait("the command to run", lambda: lines_in(ran), 60)
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 60)
    at.pause(SETTLE)
    at.check(lines_in(ran) == 1, "the command ran %d times" % lines_in(ran))
    at.send(session, "AFTERWARDS hello")
    job.once("AFTERWARDS")
