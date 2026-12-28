import fresh
import tools

NAME = "new-session-codex"
ISSUE = "#709"
SEES = "a new Codex session stays in the list and says Working before its first answer"
CHECKS = "the row is there at every look and is working until the answer comes; then the answer is in the conversation"
STAND_INS = ("Codex",)


def run(at):
    tools.codex(at)
    at.start()
    session = tools.codex_session(at, "SLOWTURN hello")
    group = fresh.listed(at, session)
    fresh.stays(at, group)
    tools.let_go(at)
    fresh.answered(at, group, lambda: fresh.shown(at, session))
