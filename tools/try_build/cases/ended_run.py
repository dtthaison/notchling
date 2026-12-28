import signal

import fresh
import tools

NAME = "ended-run"
ISSUE = "#698, #709"
SEES = "a run that was cut off no longer says Working"
CHECKS = "Codex is killed in the middle of a turn, once with the daemon and once without; both rows stop being working"
STAND_INS = ("Codex",)


def run(at):
    tools.codex(at)
    at.start()
    groups = [start(at, n) for n in range(2)]
    first, second = processes(at)
    at.keeper.signal([first], signal.SIGKILL)
    at.wait("one of the two rows to stop saying Working", lambda: [group() for group in groups].count("working") == 1, 20)
    at.halt(crash=True)
    at.keeper.signal([second], signal.SIGKILL)
    at.start()
    at.wait("the sessions in the list after the restart", lambda: all(group() for group in groups), 20)
    at.wait("the rows to stop saying Working after the restart", lambda: not any(group() == "working" for group in groups), 20)
    at.pause(2)
    at.check([group() for group in groups].count("working") == 0, "an ended run says Working again")


def start(at, number):
    ask = {"draft_folder": at.work, "text": "SLOWTURN %d" % number, "draft": "codex-new:%d" % number}
    group = fresh.listed(at, at.call("codex.send", ask)["id"])
    at.wait("the run to say Working", lambda: group() == "working", 20)
    return group


def processes(at):
    program = at.path(".local/bin/codex")
    return at.wait("the two runs", lambda: two(at, program), 10)


def two(at, program):
    found = [pid for pid, row in at.keeper.look().items() if program + " exec" in row[2].split(" HOME=")[0]]
    return found if len(found) == 2 else None
