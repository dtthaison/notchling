import json
import os
import sqlite3
import time

import world
from claude import Claude

NAME = "upgrade"
ISSUE = "#734, #749"
SEES = "after an update every setting is as it was and a waiting message still goes out"
CHECKS = "a data folder of the version at 1c0782edd is opened: same settings, database up to date, the message arrives once"
STAND_INS = ()

OLD = "1c0782edd"
MESSAGE = "INSERT INTO outbox (id, session, tool, kind, text, via, state, queued_ms, updated_ms) VALUES (?,?,'claude','prompt',?,'chat','queued',?,?)"


def run(at):
    job = Claude(at).job().rested()
    job.end()
    settings = old_folder(at, job)
    at.start(acting=False)
    listed = {row["key"]: row for row in at.call("settings.list")["settings"]}
    wrong = [key for key, value in settings.items() if listed.get(key, {}).get("value") != value]
    at.check(not wrong, "settings that are not as they were: %s" % ", ".join(wrong))
    on = [key for key, row in listed.items() if row.get("switch") and row.get("value")]
    at.check(not on, "switches that came on by themselves: %s" % ", ".join(on))
    with sqlite3.connect(database(at)) as db:
        stored = dict(db.execute("SELECT key, value FROM settings"))
        version = db.execute("PRAGMA user_version").fetchone()[0]
    at.check(version > 26, "the database is still at version %s" % version)
    lost = [key for key, value in settings.items() if json.loads(stored.get(key, "null")) != value]
    at.check(not lost, "settings that are no longer stored: %s" % ", ".join(lost))
    at.check([m["text"] for m in at.outbox()] == ["FROMBEFORE hello"], "the waiting message is not in the list: %s" % at.outbox())
    at.call("settings.set_acting", {"on": True})
    at.wait("the message from before the update", lambda: job.typed("FROMBEFORE"), 60)
    at.wait("the list of waiting messages to empty", lambda: not at.outbox(), 40)
    at.check(job.typed("FROMBEFORE") == 1, "the message was typed %d times" % job.typed("FROMBEFORE"))


def database(at):
    return os.path.join(at.data, "notchling.db")


def old_folder(at, job):
    data = os.path.join(world.HERE, "data")
    with open(os.path.join(data, "schema-%s.sql" % OLD)) as text:
        schema = text.read()
    with open(os.path.join(data, "settings-%s.json" % OLD)) as text:
        settings = json.load(text)
    now = int(time.time() * 1000)
    with sqlite3.connect(database(at)) as db:
        db.executescript(schema)
        db.executemany("INSERT INTO settings VALUES (?,?)", [(key, json.dumps(value)) for key, value in settings.items()])
        db.execute(MESSAGE, ("o" + "1" * 32, job.short, "FROMBEFORE hello", now, now))
    os.chmod(database(at), 0o600)
    return settings
