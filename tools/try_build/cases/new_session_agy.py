import fresh
import model
import tools

NAME = "new-session-antigravity"
ISSUE = "#709"
SEES = "a new Antigravity session stays in the list and says Working before its first answer"
CHECKS = "the row is there at every look and is working until the answer comes; then the answer is in the conversation"
STAND_INS = ("Antigravity",)


def run(at):
    tools.agy(at)
    at.start()
    sent = at.call("agy.send", {"draft_folder": at.work, "text": "SLOWTURN hello", "draft": "agy-new:1"})

    def group():
        row = next((row for row in at.call("agy.sessions") if row["id"] == sent["id"]), None)
        return row and ("working" if row.get("working") else "idle")

    def answer():
        items = at.call("agy.conversation", {"id": sent["id"], "peek": True})["conversation"]["items"]
        return any(item["kind"].get("data", {}).get("text") == model.ANSWER for item in items)

    fresh.stays(at, group)
    tools.let_go(at)
    fresh.answered(at, group, answer)
    at.wait("the session in the list of every tool", fresh.listed(at, sent["id"]), 20)
