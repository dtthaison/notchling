from claude import SETTLE, Claude
from world import Failed, lines_in

NAME = "send-while-restarting"
ISSUE = "#617, #731"
SEES = "a message sent just before Notchling restarts arrives, and only once"
CHECKS = "a command saved right before the daemon is killed has not run by then; the next daemon runs it, or asks when it was being typed and Retry runs it; once"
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
    asked = wait_to_run(at, ran)
    if asked:
        at.call("outbox.resend", {"id": asked})
        at.check(not wait_to_run(at, ran), "Retry left the message unsure")
    at.wait("the message to leave the list of waiting ones", lambda: not at.outbox(), 60)
    at.pause(SETTLE)
    at.check(lines_in(ran) == 1, "the command ran %d times" % lines_in(ran))
    at.send(session, "AFTERWARDS hello")
    job.once("AFTERWARDS")


def wait_to_run(at, ran):
    waiting = []

    def settled():
        waiting[:] = at.outbox()
        unsure = [row["id"] for row in waiting if row["state"] == "unsure"]
        return lines_in(ran) and "ran" or unsure and unsure[0]

    try:
        found = at.wait("the command to run", settled, 60)
    except Failed as late:
        states = [(row["state"], row.get("why")) for row in waiting]
        raise Failed("%s; waiting messages: %s" % (late, states)) from late
    return None if found == "ran" else found
