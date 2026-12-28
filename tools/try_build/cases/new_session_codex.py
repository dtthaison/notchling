import fresh
import tools

NAME = "new-session-codex"
ISSUE = "#709"
SEES = "a new Codex session stays in the list and says Working before its first answer"
CHECKS = "the row is there at every look and is working until the answer comes, and it is still there after"
STAND_INS = ("Codex",)


def run(at):
    tools.codex(at)
    at.start()
    sent = at.call("codex.send", {"draft_folder": at.work, "text": "SLOWTURN hello", "draft": "codex-new:1"})
    at.check(sent.get("id"), "Codex gave no session: %s" % sent)
    group = fresh.listed(at, sent["id"])
    fresh.stays(at, group)
    tools.let_go(at)
    fresh.answered(at, group)
