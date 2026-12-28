import json

import model
from claude import lines_of
from world import Failed

STEADY = 4
SAID = ("assistant", "agent_message")


def listed(at, session):
    def group():
        row = at.row(session, tools="all")
        return row and row.get("group")

    return group


def stays(at, group):
    at.wait("the new session in the list", group, 20, 0.1)

    def working():
        now = group()
        if not now:
            raise Failed("the new session went out of the list before its first answer")
        return now == "working"

    at.wait("the new session to be listed as working", working, 20, 0.1)
    for _ in range(STEADY * 5):
        if not working():
            raise Failed("the new session was listed as %s before its first answer" % group())
        at.pause(0.2)


def shown(at, session):
    path = (at.row(session, tools="all") or {}).get("transcriptPath")
    return bool(path) and any(answers(line) for line in lines_of(path))


def answers(line):
    kind = (line.get("payload") or {}).get("type") or line.get("t") or line.get("type")
    return kind in SAID and model.ANSWER in json.dumps(line)


def answered(at, group, answer):
    at.wait("the end of the first turn", lambda: group() != "working", 30)
    at.check(group(), "the new session went out of the list after its first answer")
    try:
        at.wait("the answer", answer, 10)
    except Failed:
        raise Failed("the first turn ended without an answer in the conversation")
