import json
import os
import sqlite3
import time

import world
from claude import Claude

NAME = "upgrade"
ISSUE = "#734, #749"
SEES = "after an update every setting is as it was and a waiting message still goes out"
CHECKS = "a data folder of the version at 1c0782edd is opened: same settings, a database like a new one, the message arrives once"
STAND_INS = ()

OLD = "1c0782edd"
MESSAGE = "INSERT INTO outbox (id, session, tool, kind, text, via, state, queued_ms, updated_ms) VALUES (?,?,'claude','prompt',?,'chat','queued',?,?)"


def run(at):
    job = Claude(at).job().rested()
    job.end()
    version, parts = new_folder(at)
    settings = old_folder(at, job)
    at.start(acting=False)
    listed = {row["key"]: row for row in at.call("settings.list")["settings"]}
    wrong = [key for key, value in settings.items() if listed.get(key, {}).get("value") != value]
    at.check(not wrong, "settings that are not as they were: %s" % ", ".join(wrong))
    on = [key for key, row in listed.items() if row.get("switch") and row.get("value")]
    at.check(not on, "switches that came on by themselves: %s" % ", ".join(on))
    with sqlite3.connect(database(at)) as db:
        stored = dict(db.execute("SELECT key, value FROM settings"))
    now, has = shape(database(at))
    at.check(now == version, "the database is at version %s, a new one at %s" % (now, version))
    at.check(parts <= has, "the database lacks what a new one has: %s" % ", ".join(sorted(parts - has)))
    lost = [key for key, value in settings.items() if json.loads(stored.get(key, "null")) != value]
    at.check(not lost, "settings that are no longer stored: %s" % ", ".join(lost))
    at.check([m["text"] for m in at.outbox()] == ["FROMBEFORE hello"], "the waiting message is not in the list: %s" % at.outbox())
    at.call("settings.set_acting", {"on": True})
    job.once("FROMBEFORE")


def database(at):
    return os.path.join(at.data, "notchling.db")


def shape(path):
    with sqlite3.connect(path) as db:
        names = db.execute("SELECT type, name FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'").fetchall()
        parts = {"%s %s" % pair for pair in names}
        for kind, name in names:
            if kind == "table":
                parts |= {"%s.%s" % (name, column[1]) for column in db.execute('PRAGMA table_info("%s")' % name)}
        return db.execute("PRAGMA user_version").fetchone()[0], parts


def new_folder(at):
    at.start(acting=False)
    found = shape(database(at))
    at.halt()
    os.rename(at.data, at.path("new"))
    os.mkdir(at.data)
    return found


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
