import os
import sys

import world


def install(at, name):
    with open(os.path.join(world.HERE, "stand_ins", name + ".py")) as text:
        world.script(at.path(".local/bin", name), "#!%s\n%s" % (sys.executable, text.read()))


def codex(at):
    install(at, "codex")


def agy(at):
    install(at, "agy")


def codex_session(at, text, number=1):
    known = {row["id"] for row in at.rows(tools="all")}
    sent = at.call("codex.send", {"draft_folder": at.work, "text": text, "draft": "codex-new:%d" % number})

    def new():
        return next((row["id"] for row in at.rows(tools="all") if row["id"] not in known and row.get("cwd") == at.work), None)

    return sent.get("id") or at.wait("the new Codex session", new, 20)


def let_go(at):
    with open(at.path("let-go"), "w"):
        pass


def endpoint(at):
    fake = {
        "name": "fake",
        "preset": "custom",
        "url": at.model().url + "/v1",
        "models": ["fake-a"],
        "entry": None,
        "owned": False,
        "probe": None,
        "updated": 0,
    }
    world.write_json(os.path.join(at.data, "agent-endpoints.json"), {"version": 1, "endpoints": [fake]})
