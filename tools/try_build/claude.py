import glob
import json
import os
import re
import shutil

import model
import world

SETTLE = 4
USUAL = (".local/bin/claude",)
SHARED = ("/opt/homebrew/bin/claude", "/usr/local/bin/claude")


def program():
    home = world.real_home()
    found = [os.path.join(home, path) for path in USUAL] + list(SHARED) + [shutil.which("claude") or ""]
    return next((os.path.realpath(path) for path in found if path and os.access(path, os.X_OK)), None)


def lines_of(path):
    try:
        with open(path, errors="replace") as lines:
            for line in lines:
                try:
                    yield json.loads(line)
                except ValueError:
                    pass
    except OSError:
        return


def alive(pid):
    try:
        os.kill(int(pid), 0)
        return True
    except (OSError, TypeError, ValueError):
        return False


class Claude:
    def __init__(self, at, trusted=True):
        found = program()
        if not found:
            raise world.Skipped("Claude Code is not on this Mac")
        self.at = at
        self.bin = at.path(".local/bin/claude")
        os.symlink(found, self.bin)
        env = {
            "ANTHROPIC_AUTH_TOKEN": "made-up",
            "ANTHROPIC_BASE_URL": at.model().url,
            "DISABLE_AUTOUPDATER": "1",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        }
        world.write_json(at.path("claude/settings.json"), {"env": env})
        projects = {at.work: {"hasTrustDialogAccepted": True}} if trusted else {}
        world.write_json(at.path(".claude.json"), {"hasCompletedOnboarding": True, "projects": projects})

    def run(self, *args, **more):
        return self.at.run([self.bin, *args], **more)

    def trust_only(self, *folders):
        left = self.at.keeper.stop()
        if left:
            raise world.Failed("programs of Claude Code did not stop: %s" % left)
        path = self.at.path(".claude.json")
        with open(path) as kept:
            told = json.load(kept)
        told["projects"] = {folder: {"hasTrustDialogAccepted": True} for folder in folders}
        world.write_json(path, told)

    def job(self, prompt="say hi", cwd=None):
        code, said = self.run("--bg", prompt, cwd=cwd)
        found = re.search(r"\b[0-9a-f]{8}\b", said)
        if not found:
            raise world.Failed("claude --bg gave no job (code %s): %s" % (code, said.strip()[-200:]))
        return Job(self, found[0])


class Job:
    def __init__(self, claude, short):
        self.claude = claude
        self.at = claude.at
        self.short = short

    def state_path(self):
        return self.at.path("claude/jobs", self.short, "state.json")

    def state(self):
        try:
            with open(self.state_path()) as state:
                return json.load(state)
        except (OSError, ValueError):
            return {}

    def rested(self):
        def quiet():
            return self.state().get("state") in ("done", "blocked", "idle") and self.answers() > 0

        self.at.wait("the first answer of the session", quiet, 45)
        return self

    def end(self):
        self.claude.run("stop", self.short)
        self.at.wait("the session to end", lambda: not self.process(), 20)
        state = self.state()
        state["state"] = "done"
        world.write_json(self.state_path(), state)

    def process(self):
        for path in glob.glob(self.at.path("claude/sessions/*.json")):
            for session in lines_of(path):
                if (session.get("sessionId") or "").startswith(self.short) and alive(session.get("pid")):
                    return session["pid"]
        return None

    def files(self):
        return glob.glob(self.at.path("claude/projects/*/*.jsonl"))

    def conversations(self):
        return {os.path.basename(path)[: -len(".jsonl")] for path in self.files()}

    def lines(self, conversation=None):
        for path in self.files():
            if conversation is None or os.path.basename(path) == conversation + ".jsonl":
                yield from lines_of(path)

    def compacted(self):
        return any(line.get("subtype") == "compact_boundary" for line in self.lines())

    def answers(self):
        return sum(1 for line in self.lines() if line.get("type") == "assistant")

    def typed(self, needle, conversation=None):
        count = 0
        for line in self.lines(conversation):
            content = (line.get("message") or {}).get("content")
            if line.get("type") == "user" and needle in json.dumps(content):
                count += 1
        return count

    def typing(self):
        attach = "%s attach %s" % (self.claude.bin, self.short)
        return any(row.command.startswith(attach) for row in self.at.keeper.look().values())

    def once(self, needle, seconds=60):
        at = self.at
        at.wait("%s in the conversation" % needle, lambda: self.typed(needle), seconds)
        at.wait("the list of waiting messages to empty", lambda: not at.outbox(self.id()), 40)
        at.pause(SETTLE)
        at.check(self.typed(needle) == 1, "%s is in the conversation %d times" % (needle, self.typed(needle)))

    def id(self):
        row = self.at.wait("the session in the list", lambda: self.at.row(self.short), 30)
        return row["id"]
