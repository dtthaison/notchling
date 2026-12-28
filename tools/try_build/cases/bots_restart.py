import os

import tools
import world

NAME = "bots-after-restart"
ISSUE = "#748"
SEES = "after a restart the bots' helper runs do not stand in the Sidebar as sessions of their own"
CHECKS = "a bot answers after a restart, and at no look a run of its helper is listed as a session of the user"
STAND_INS = ("Codex",)


def run(at):
    tools.codex(at)
    levels = [{"effort": "low"}, {"effort": "high"}]
    fake = {"slug": "fake-c", "visibility": "list", "priority": 1, "supported_reasoning_levels": levels}
    world.write_json(at.path("codex/models_cache.json"), {"models": [fake]})
    pick = {"model": "fake-c", "effort": "high", "roles": ["judge", "read"]}
    world.write_json(os.path.join(at.data, "catalog.json"), {"codex": {"picks": [pick]}})
    at.start()
    bots_on(at)
    at.call("bots.personal.install")
    at.restart()
    bots_on(at)
    at.call("bots.say", {"bot": "assistant", "text": "SLOWTURN hello"})
    at.wait("the helper's run", lambda: rollouts(at), 20)
    for _ in range(12):
        not_listed(at)
        at.pause(0.25)
    tools.let_go(at)
    at.wait("the bot's answer", lambda: turn(at)["state"] == "answered", 30)
    for _ in range(8):
        not_listed(at)
        at.pause(0.25)


def bots_on(at):
    at.call("settings.set_switch", {"switch": "bots", "on": True})


def turn(at):
    return at.call("bots.turns", {"bot": "assistant"})["turns"][0]


def rollouts(at):
    return [name for _, _, names in os.walk(at.path("codex/sessions")) for name in names]


def not_listed(at):
    wrong = [row for row in at.rows(tools="all") if not row.get("delegated")]
    at.check(not wrong, "the helper's run is listed as a session: %s" % ", ".join(row["name"] + ", " + row["label"] for row in wrong))
