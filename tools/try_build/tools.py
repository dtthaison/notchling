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
