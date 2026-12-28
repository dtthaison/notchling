import os

import api
from claude import SETTLE, Claude
from world import Failed

NAME = "untrusted-folder"
ISSUE = "#747"
SEES = "a message to a session in a folder Claude Code doesn't trust can be sent after Trust Folder in Chat"
CHECKS = "the message says the folder isn't trusted, Trust Folder is accepted, the message arrives once"
STAND_INS = ()
SECONDS = 110


def run(at):
    claude = Claude(at)
    plain, inner = at.path("plain"), at.path("work", "inner")
    os.makedirs(plain)
    os.makedirs(os.path.join(inner, ".git"))
    claude.trust_only(at.work, plain, inner)
    jobs = {"a plain folder": claude.job(cwd=plain), "a repository in a trusted folder": claude.job(cwd=inner)}
    for job in jobs.values():
        job.rested()
    for job in jobs.values():
        job.end()
    claude.trust_only(at.work)
    at.start()
    words = ("UNTRUSTED plain", "UNTRUSTED inner")
    for job, text in zip(jobs.values(), words):
        at.send(job.id(), text)
    for (what, job), folder, text in zip(jobs.items(), (plain, inner), words):
        trust(at, what, job, folder, text)


def trust(at, what, job, folder, text):
    session = job.id()
    found = {}

    def told():
        found.update(next(iter(at.outbox(session)), {}))
        return found.get("why") == "untrusted"

    try:
        at.wait("untrusted", told, 15)
    except Failed:
        raise Failed("%s: the message says %s, not that the folder isn't trusted" % (what, found.get("why") or found.get("state")))
    try:
        at.call("folder.trust", {"folder": folder})
    except api.Refused as refused:
        raise Failed("%s: Trust Folder was refused: %s" % (what, refused.reason))
    at.wait("%s: the message after Trust Folder" % what, lambda: job.typed(text), 40)
    at.wait("%s: the waiting message to go" % what, lambda: not at.outbox(session), 40)
    at.pause(SETTLE)
    at.check(job.typed(text) == 1, "%s: typed %d times" % (what, job.typed(text)))
