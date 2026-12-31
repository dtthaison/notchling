import os

import tools
from claude import SETTLE

NAME = "setup-ends"
ISSUE = "#738"
SEES = "Set Up shows a card with jobs to tick, and when the job ends the Inbox says the setup is finished"
CHECKS = "a second press returns the same card, one notice after the ticked job, none again after a restart"
STAND_INS = ("Codex",)
SECONDS = 150
NOTICE = "checks-setup:"
FILES = {
    "Cargo.toml": '[package]\nname = "shop-web"\nversion = "0.1.0"\n',
    "Cargo.lock": "version = 3\n",
    "src/lib.rs": "pub fn a() {}\n",
}


def run(at):
    tools.codex(at)
    project = repository(at)
    at.start()
    press = {"path": project, "ask": True, "reason": "Settings > Checks"}
    card = at.call("checks.setup.request", press)["request"]
    at.check(card["kind"] == "checks_setup", "Set Up opened a %s card" % card["kind"])
    jobs = [part["id"] for part in card["parts"] if part["kind"] == "job" and part["ticked"]]
    at.check(jobs, "the card ticks no job: %s" % [part["id"] for part in card["parts"]])
    again = at.call("checks.setup.request", press)["request"]
    at.check(again["id"] == card["id"], "a second press opened another card")
    answer = dict(card["change"]["apply"]["args"], consentId=card["id"], parts=jobs[:1])
    at.call("checks.setup.apply", answer)
    found = at.wait("the notice that the setup is finished", lambda: notices(at), 60)
    at.check(found[0]["id"] == NOTICE + card["id"], "the notice is %s" % found[0]["id"])
    setups = at.call("checks.upgrades.list", {"path": project})["setups"]
    at.check(setups[0]["ended"], "the list says the setup has not ended: %s" % setups)
    at.call("inbox.answer", {"id": found[0]["id"], "action": "done"})
    at.restart()
    at.pause(SETTLE)
    at.check(len(notices(at)) == 0, "the dismissed notice came back")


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
