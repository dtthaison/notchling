import sys

import api
import draining
from claude import Claude
from world import Failed, Skipped

NAME = "send-lost-connections"
ISSUE = "#662"
SEES = "a message still arrives, once, after macOS broke the service's listening socket"
CHECKS = "the listening socket of the daemon is brought into the state a look at a starting child leaves it in; new connections are answered all the same, and a message sent over one is in the conversation once"
STAND_INS = ()
SECONDS = 150
CONNECTIONS = 3
CALLS = 3
PAUSE = 0.3
ANSWERS_WITHIN = 10


def run(at):
    if sys.platform != "darwin":
        raise Skipped("only macOS leaves a listening socket in this state")
    job = Claude(at).job().rested()
    job.end()
    at.start()
    session = job.id()
    break_listener(at)
    answered_anew(at)
    answers = job.answers()
    at.send(session, "STILLTHERE now")
    answered_anew(at)
    job.once("STILLTHERE")
    at.wait("the answer", lambda: job.answers() > answers, 30)
    answered_anew(at)
    at.check(at.daemon.poll() is None, "the service ended instead of keeping its connections")


def break_listener(at):
    pid = at.daemon.pid
    number = draining.listener(pid, at.socket)
    at.check(number is not None, "the fault couldn't be brought about: the listening socket of the service was not found")
    broke = draining.bring_about(pid, number, lambda: at.call("git.status", {"cwd": at.work}))
    if not broke:
        raise Skipped("the fault couldn't be brought about in %d s" % draining.SECONDS)


def answered_anew(at):
    try:
        for _ in range(CONNECTIONS):
            at.link.close()
            at.link = at.connect(timeout=ANSWERS_WITHIN)
            for _ in range(CALLS):
                at.pause(PAUSE)
                at.rows()
    except (OSError, api.Gone) as error:
        raise Failed("a new connection is not answered: %s" % error)
