import os

import tools
import world

NAME = "bots-after-restart"
ISSUE = "#748"
SEES = "after a restart the bots' helper runs do not stand in the Sidebar as sessions of their own"
CHECKS = "a bot answers after a restart; its helper's run is never listed, while a younger Codex session of the user is"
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
    at.wait("the helper's run", lambda: len(rollouts(at)) == 1, 20)
    mine = tools.codex_session(at, "SLOWTURN mine")
    at.wait("the user's own Codex session in the list", lambda: at.row(mine, tools="all"), 20)
    at.check(len(rollouts(at)) == 2, "Codex made %d sessions, not the helper's and the user's" % len(rollouts(at)))
    looks(at, mine, 12)
    tools.let_go(at)
    at.wait("the bot's answer", lambda: turn(at)["state"] == "answered", 30)
    looks(at, mine, 8)


def bots_on(at):
    at.call("settings.set_switch", {"switch": "bots", "on": True})


def turn(at):
    return at.call("bots.turns", {"bot": "assistant"})["turns"][0]


def rollouts(at):
    return [name for _, _, names in os.walk(at.path("codex/sessions")) for name in names]


def looks(at, mine, times):
    for _ in range(times):
        rows = at.rows(tools="all")
        at.check(any(row["id"] == mine for row in rows), "the user's own Codex session went out of the list")
        wrong = [row for row in rows if row["id"] != mine and not row.get("delegated")]
        told = ", ".join("%s, %s" % (row["name"], row["label"]) for row in wrong)
        at.check(not wrong, "the helper's run is listed as a session: %s" % told)
        at.pause(0.25)
