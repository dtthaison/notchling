from __future__ import annotations

import os
import shutil
import subprocess
import sys
import unittest
from collections import Counter
from pathlib import Path
from typing import Dict

import ftl
from tests.helpers import Workdir, small_tree

TOOLS = Path(__file__).resolve().parents[1]
REPO = TOOLS.parents[1]
GIT_ENV = {
    **{key: value for key, value in os.environ.items() if not key.startswith("GIT_")},
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_AUTHOR_NAME": "t",
    "GIT_AUTHOR_EMAIL": "t@example.com",
    "GIT_COMMITTER_NAME": "t",
    "GIT_COMMITTER_EMAIL": "t@example.com",
}


class Repo:
    def __init__(self, work: Workdir):
        self.path = work.path
        self.locales = work.locales
        shutil.copytree(TOOLS, self.path / "tools/locale", ignore=shutil.ignore_patterns("tests", "__pycache__"))
        self.write(".gitignore", "__pycache__/\n")
        self.git("init", "-q", "-b", "main")

    def write(self, rel: str, text: str) -> None:
        target = self.path / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def run(self, *command: str) -> subprocess.CompletedProcess:
        return subprocess.run(command, cwd=self.path, env=GIT_ENV, capture_output=True, text=True, timeout=15)

    def git(self, *args: str) -> str:
        done = self.run("git", *args)
        if done.returncode:
            raise AssertionError(f"git {' '.join(args)}: {done.stdout}{done.stderr}")
        return done.stdout

    def generate(self, *extra: str) -> subprocess.CompletedProcess:
        return self.run(sys.executable, "tools/locale/gen.py", *extra)

    def commit(self, message: str) -> None:
        done = self.generate()
        if done.returncode:
            raise AssertionError(done.stderr)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def messages(self, rel: str):
        return ftl.parse(self.locales.joinpath(rel).read_text(encoding="utf-8"), rel).messages

    def insert(self, rel: str, after: str, text: str) -> None:
        path = self.locales / rel
        lines = path.read_text(encoding="utf-8").split("\n")
        at = next(msg.last for msg in self.messages(rel) if msg.key == after)
        lines[at:at] = text.split("\n")
        path.write_text("\n".join(lines), encoding="utf-8")

    def branch(self, name: str, rel: str, after: str, text: str, files: Dict[str, str]) -> None:
        self.git("checkout", "-q", "-b", name, "main")
        self.insert(rel, after, text)
        for path, content in files.items():
            self.write(path, content)
        self.commit(name)


class MergeTests(unittest.TestCase):
    def assert_merges(self, repo: Repo, case: str) -> None:
        merged = repo.run("git", "merge", "-q", "--no-edit", f"{case}-one")
        if merged.returncode:
            repo.git("merge", "--abort")
        self.assertEqual(merged.returncode, 0, merged.stdout[-2000:] + merged.stderr[-2000:])
        checked = repo.generate("--check")
        self.assertEqual((checked.returncode, checked.stderr), (0, ""))

    def test_two_branches_add_a_word_to_the_same_section_of_the_real_words(self):
        work = Workdir()
        self.addCleanup(work.cleanup)
        shutil.copytree(REPO / "locales", work.locales)
        repo = Repo(work)
        rel = "en/mac/chat.ftl"
        repo.commit("base")
        messages = repo.messages(rel)
        group = Counter(msg.group for msg in messages if msg.group).most_common(1)[0][0]
        section = [msg.key for msg in messages if msg.group == group]
        self.assertGreater(len(section), 5)
        repo.branch("real-one", rel, section[len(section) // 2], "chat-merge-probe-one = One", {})
        repo.branch("real-two", rel, section[-2], "chat-merge-probe-two = Two", {})
        self.assert_merges(repo, "real")
        self.assertIn("chat-merge-probe-one", repo.git("show", "HEAD:crates/locale/src/generated/mac_chat.rs"))
        self.assertIn("chat-merge-probe-two", repo.git("show", "HEAD:crates/locale/src/generated/mac_chat.rs"))

    def test_words_that_touch_the_same_generated_parts_merge(self):
        words = "\n".join(f"chat-{name} = {text}" for name, text in (
            ("move", "Move"), ("cancel", "Cancel"), ("cancel-all", "Cancel"), ("send", "Send"),
            ("open", "Open"), ("close", "Close"), ("rename", "Rename"), ("copy", "Copy"),
        ))
        work = small_tree(
            {
                "en/shared.ftl": "language-name = English\n",
                "en/mac/chat.ftl": f"## Row\n\n{words}\n",
                "pt/shared.ftl": "language-name = Português\n",
                "pt/mac/chat.ftl": "chat-move = Mover\nchat-open = Abrir\nchat-copy = Copiar\n",
            },
            ship=("en", "pt"),
        )
        self.addCleanup(work.cleanup)
        repo = Repo(work)
        repo.commit("base")
        plural = "chat-files = { $count ->\n    [one] a file\n   *[other] { $count } files\n}"
        cases = {
            "neighbours-by-key": (
                ("en/mac/chat.ftl", "move", "chat-new-one = One"), ("en/mac/chat.ftl", "rename", "chat-new-two = Two"),
            ),
            "first-plural-and-first-variable": (
                ("en/mac/chat.ftl", "send", plural), ("en/mac/chat.ftl", "close", "chat-named = Named { $name }"),
            ),
            "same-text-as-a-neighbour": (
                ("en/mac/chat.ftl", "move", "chat-cancel-one = Cancel"),
                ("en/mac/chat.ftl", "cancel", "chat-two = Two"),
            ),
            "a-word-and-a-translation": (
                ("en/mac/chat.ftl", "cancel", "chat-one = One"),
                ("pt/mac/chat.ftl", "open", "chat-close = Fechar"),
            ),
        }
        for case, sides in cases.items():
            with self.subTest(case=case):
                for side, (rel, after, text) in zip(("one", "two"), sides):
                    repo.branch(f"{case}-{side}", rel, f"chat-{after}", text, {})
                self.assert_merges(repo, case)

    def test_words_the_engine_uses_merge(self):
        names = ("move", "send", "open", "close", "rename", "copy")
        words = "\n".join(f"chat-{name}-it = {name.capitalize()}" for name in names)
        work = small_tree({"en/shared.ftl": "language-name = English\n", "en/mac/chat.ftl": f"{words}\n"})
        self.addCleanup(work.cleanup)
        repo = Repo(work)
        for name in names:
            repo.write(f"crates/core/src/{name}.rs", f"crate::words::chat::{name}_it();\n")
        repo.commit("base")
        for side, after in (("one", "move"), ("two", "rename")):
            use = {f"crates/core/src/{side}.rs": f"crate::words::chat::new_{side}();\n"}
            repo.branch(f"engine-{side}", "en/mac/chat.ftl", f"chat-{after}-it", f"chat-new-{side} = New", use)
        self.assert_merges(repo, "engine")
        mirror = repo.git("show", "HEAD:crates/core/src/words/mirror.rs")
        self.assertIn('text("chat-new-one")', mirror)
        self.assertIn('text("chat-new-two")', mirror)


if __name__ == "__main__":
    unittest.main()
