import os
import sqlite3

from claude import SETTLE, Claude

NAME = "unsent-card-stopped"
ISSUE = "#809"
SEES = "Send on the Messages Not Sent card wakes a stopped session and the message arrives"
CHECKS = "a week old message to a stopped session: the card says Resume and Send, one press, the message arrives once and no card comes back"
STAND_INS = ()

OVER_A_WEEK_MS = 8 * 86400 * 1000


def run(at):
    job = Claude(at).job().rested()
    at.start()
    session = job.id()
    at.call("session.stop", {"id": session})
    at.wait("the session to stop", lambda: not job.process() and job.state().get("state") == "stopped", 30)
    at.send(session, "WEEKOLD hello")
    at.wait("the message to be kept as stopped", lambda: states(at) == ["stopped"], 30)
    at.halt()
    age(at)
    at.start()
    card = at.wait("the card of the unsent message", lambda: cards(at), 20)[0]
    labels = [action["label"] for action in card["actions"] if action["primary"]]
    at.check(labels == ["Resume and Send"], "the card's button says %s" % labels)
    at.check(job.typed("WEEKOLD") == 0, "the message was typed before Send was pressed")
    at.call("inbox.answer", {"id": card["id"], "action": "send"})
    job.once("WEEKOLD", 40)
    at.pause(SETTLE)
    at.check(not cards(at), "the card came back: %s" % [found["detail"] for found in cards(at)])


def age(at):
    with sqlite3.connect(os.path.join(at.data, "notchling.db")) as db:
        db.execute("UPDATE outbox SET queued_ms = queued_ms - ?", (OVER_A_WEEK_MS,))


def states(at):
    return [message["state"] for message in at.outbox()]


def cards(at):
    listed = at.call("inbox.list")
    return [item for item in listed["items"] if item["kind"] == "outbox_unsent" and item["state"] == "open"]
