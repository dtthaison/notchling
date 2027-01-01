import os

import tools
import world
from claude import SETTLE

NAME = "setup-ends"
ISSUE = "#738"
SEES = "Set Up shows a card with jobs to tick, and when they end the Inbox says once that the setup is finished"
CHECKS = "a second press returns the same card, one notice and no badge after a restart during a job, one branch with the commits of both jobs, no notice once dismissed"
STAND_INS = ("Codex",)
SECONDS = 60
NOTICE = "checks-setup:"
PICKED = ["job:rust.rustfmt", "job:rust.cargo-deny"]
FILES = {
    "Cargo.toml": '[package]\nname = "shop-web"\nversion = "0.1.0"\n',
    "Cargo.lock": "version = 3\n",
    "src/lib.rs": "pub fn a() {}\n",
}


def run(at):
    tools.codex(at)
    model = {"slug": "gpt-6-sol", "supported_reasoning_levels": [{"effort": "high"}]}
    world.write_json(at.path("codex/models_cache.json"), {"models": [model]})
    world.write_json(at.path("codex-writes.json"), {"deny.toml": "[bans]\n"})
    with open(at.path("hold-codex"), "w"):
        pass
    project = repository(at)
    at.start()
    press = {"path": project, "ask": True, "reason": "Settings > Checks"}
    card = at.call("checks.setup.request", press)["request"]
    at.check(card["kind"] == "checks_setup", "Set Up opened a %s card" % card["kind"])
    jobs = [part["id"] for part in card["parts"] if part["kind"] == "job" and part["ticked"]]
    at.check(set(PICKED) <= set(jobs), "the card doesn't tick %s: %s" % (PICKED, jobs))
    again = at.call("checks.setup.request", press)["request"]
    at.check(again["id"] == card["id"], "a second press opened another card")
    answer = dict(card["change"]["apply"]["args"], consentId=card["id"], parts=PICKED)
    act(at)
    at.call("checks.setup.apply", answer)
    at.wait("the first job's builder", lambda: os.path.exists(at.path("codex-holding")), 20)
    at.check(not notices(at), "the notice came while a job ran")
    at.restart(crash=True)
    act(at)
    tools.let_go(at)
    found = at.wait("the notice that the setup is finished", lambda: notices(at), 20)
    at.check(len(found) == 1, "%d notices for one setup" % len(found))
    at.check(found[0]["id"] == NOTICE + card["id"], "the notice is %s" % found[0]["id"])
    at.check("1 of 2 jobs are ready" in found[0]["title"], "the title is %s" % found[0]["title"])
    at.check("restarted" in found[0]["detail"], "the stopped job is not told: %s" % found[0]["detail"])
    at.check(found[0].get("needs_you") is False, "a ready job still counts in the badge")
    setups = at.call("checks.upgrades.list", {"path": project})["setups"]
    at.check(setups[0]["ended"], "the list says the setup has not ended: %s" % setups)
    one_branch(at, project, setups[0])
    at.call("inbox.answer", {"id": found[0]["id"], "action": "done"})
    at.restart()
    at.pause(SETTLE)
    at.check(len(notices(at)) == 0, "the dismissed notice came back")


def one_branch(at, project, setup):
    stopped = next(job["job"] for job in setup["jobs"] if job["state"] != "filled")
    world.write_json(at.path("codex-writes.json"), {"rustfmt.toml": "max_width = 100\n"})
    at.call("checks.upgrades.answer", {"path": project, "job": stopped, "answer": "start"})

    def ready():
        now = at.call("checks.upgrades.list", {"path": project})["setups"][0]
        return now if now["ended"] and all(job["state"] == "filled" for job in now["jobs"]) else None

    both = at.wait("the stopped job, started again", ready, 20)
    code, log = at.run(["git", "log", "--format=%s", "origin/HEAD.." + both["branch"]], cwd=project)
    wanted = sorted("upgrade " + job["job"] for job in both["jobs"])
    at.check(code == 0 and sorted(log.strip().split("\n")) == wanted, "%s holds %s, not %s" % (both["branch"], log, wanted))


def act(at):
    picks = (("costPicks", "code.codex=gpt-6-sol high"), ("delegateCodex", True), ("delegateAgy", False))
    for name, value in picks:
        at.call("settings.set", {"key": name, "value": value})
    at.call("settings.set_acting", {"on": True})


def notices(at):
    listed = at.call("inbox.list")
    return [item for item in listed["items"] if item["id"].startswith(NOTICE) and item["state"] == "open"]


def repository(at):
    project = at.path("work", "shop-web")
    for name, text in FILES.items():
        path = os.path.join(project, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as out:
            out.write(text)
    who = ["-c", "user.name=Try", "-c", "user.email=try@example.com", "-c", "commit.gpgsign=false"]
    for step in (
        ["init", "-q", "-b", "main", "--template="],
        ["add", "-A"],
        ["commit", "-q", "-m", "base"],
        ["update-ref", "refs/remotes/origin/main", "HEAD"],
        ["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"],
    ):
        code, out = at.run(["git", *who, *step], cwd=project)
        at.check(code == 0, "git %s: %s" % (step[0], out))
    return project
