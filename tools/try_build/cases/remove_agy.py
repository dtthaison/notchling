import datetime
import json
import os
import sqlite3

import tools

NAME = "remove-antigravity"
ISSUE = "#753"
SEES = "an Antigravity session can be removed, and stays away until it goes on"
CHECKS = "Remove takes it out of the list; a rewritten index doesn't bring it back; a new step does"
STAND_INS = ("Antigravity",)

SESSION = "0f1e2d3c-1111-4222-8333-444455556666"
ROW = "agy:" + SESSION
TABLE = """CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT,
    preview TEXT, step_count INTEGER, workspace_uris TEXT, status TEXT, last_modified_time TEXT,
    nesting_depth INTEGER, parent_conversation_id TEXT)"""


def run(at):
    tools.agy(at)
    index(at, steps=9, minutes=30)
    at.start()
    at.wait("the ended session in the list", lambda: listed(at), 20)
    at.call("session.remove", {"id": ROW})
    stays_away(at, "after Remove")
    index(at, steps=9, minutes=0)
    stays_away(at, "after Antigravity wrote its index anew")
    index(at, steps=11, minutes=0)
    at.wait("the session that went on, back in the list", lambda: listed(at), 20)


def listed(at):
    return at.row(ROW, tools="all")


def stays_away(at, when):
    for _ in range(16):
        at.check(not listed(at), "the removed session is in the list " + when)
        at.pause(0.5)


def index(at, steps, minutes):
    root = at.path("gemini/antigravity-cli")
    os.makedirs(root, exist_ok=True)
    now = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(minutes=minutes)
    folder = json.dumps(["file://" + at.path("gone")])
    row = (SESSION, "Ended", "Ended", steps, folder, "IDLE", now.strftime("%Y-%m-%d %H:%M:%S"), 0, None)
    with sqlite3.connect(os.path.join(root, "conversation_summaries.db")) as db:
        db.execute(TABLE)
        db.execute("INSERT OR REPLACE INTO conversation_summaries VALUES (?,?,?,?,?,?,?,?,?)", row)
