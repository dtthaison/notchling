import json
import unittest

from guard import gate, preview
from tests.helpers import commit, head_of, make_repo

GAPS = preview.GAPS.as_posix()


def gaps(*names):
    return json.dumps({"entries": list(names)})


def fragment(text):
    return "---\nkind: feature\n---\n" + text + "\n"


class PreviewTests(unittest.TestCase):
    def reasons(self, base_files, head_files):
        repo = make_repo(base_files)
        base = head_of(repo)
        head = commit(repo, head_files)
        return gate.preview_reasons(repo, base, head)

    def test_only_the_four_gate_capabilities_make_a_preview(self):
        text = gaps("notchling session.new", "codex turn.hold", "claude version.update",
                    "antigravity account.manage", "codex session.new.agent")
        self.assertEqual(preview.preview_tools(text), {"notchling", "antigravity"})

    def test_no_file_means_no_preview(self):
        self.assertEqual(preview.preview_tools(None), set())

    def test_a_fragment_calling_a_preview_tool_a_provider_is_refused(self):
        base = {GAPS: gaps("notchling turn.send")}
        reasons = self.reasons(base, {"changes/agent.md": fragment(
            "Notchling Agent is now a provider like Claude Code, Codex and Antigravity.")})
        self.assertEqual(len(reasons), 1)
        self.assertTrue(reasons[0].startswith("GUARD-PREVIEW:"))
        self.assertIn("changes/agent.md", reasons[0])
        self.assertIn("notchling", reasons[0])

    def test_saying_preview_passes(self):
        base = {GAPS: gaps("notchling turn.send")}
        self.assertEqual(self.reasons(base, {"changes/agent.md": fragment(
            "Notchling Agent is a provider in preview: sending a message is not built yet.")}), [])

    def test_a_tool_without_gate_gaps_may_be_called_a_provider(self):
        base = {GAPS: gaps("codex turn.hold")}
        self.assertEqual(self.reasons(base, {"changes/codex.md": fragment(
            "Codex is a provider with its own accounts.")}), [])

    def test_a_fragment_that_does_not_say_provider_passes(self):
        base = {GAPS: gaps("notchling session.new")}
        self.assertEqual(self.reasons(base, {"changes/agent.md": fragment(
            "Notchling Agent sessions show their endpoint on the row.")}), [])

    def test_the_readme_and_other_files_are_not_fragments(self):
        base = {GAPS: gaps("notchling session.new")}
        said = "Notchling Agent is a provider."
        self.assertEqual(self.reasons(base, {"changes/README.md": said, "docs/x.md": said,
                                             "changes/sub/y.md": said}), [])

    def test_a_fragment_that_was_not_touched_is_left_alone(self):
        said = fragment("Notchling Agent is a provider.")
        base = {GAPS: gaps("notchling session.new"), "changes/old.md": said}
        self.assertEqual(self.reasons(base, {"x": "1\n"}), [])

    def test_an_unreadable_gaps_file_is_a_reason(self):
        base = {GAPS: gaps("notchling session.new")}
        reasons = self.reasons(base, {GAPS: "{ not json"})
        self.assertEqual(len(reasons), 1)
        self.assertIn("unreadable", reasons[0])

    def test_checkin_includes_the_preview_rule(self):
        repo = make_repo({GAPS: gaps("notchling session.new")})
        base = head_of(repo)
        head = commit(repo, {"changes/a.md": fragment("Notchling Agent is a provider.")})
        found = gate.checkin_reasons(repo, base, head)
        self.assertTrue(any(r.startswith("GUARD-PREVIEW:") for r in found))

    def offending(self, text, tools=("antigravity", "notchling"), kind="feature"):
        body = "---\nkind: %s\n---\n%s\n" % (kind, text)
        return preview.offenders(body, set(tools))

    def test_ordinary_sentences_are_not_flagged(self):
        for text in (
            "Fixed a crash when switching provider accounts in Antigravity.",
            "Antigravity support is listed in notchling providers.",
            "Antigravity shows up in `notchling providers --json`.",
            "Claude Code is now a provider with lanes; Antigravity sessions refresh faster.",
            "Antigravity sessions are listed under provider accounts.",
            "Notchling now supports Codex as a provider.",
            "Notchling Agent sessions show their endpoint on the row.",
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [])

    def test_claims_are_flagged_in_their_usual_forms(self):
        for text, tool in (
            ("Antigravity is a provider.", "antigravity"),
            ("Notchling Agent is now a provider like Claude Code, Codex and Antigravity.", "notchling"),
            ("Claude Code, Codex and Notchling Agent are providers.", "notchling"),
            ("Added Notchling Agent as a full provider.", "notchling"),
            ("Notchling's agent is a provider.", "notchling"),
            ("Notchling is a provider like Codex.", "notchling"),
            ("Notchling Agent is now first-class.", "notchling"),
            ("Notchling Agent is now a full provider (no longer a preview).", "notchling"),
            ("HTML preview in Notchling Agent, now a full provider.", "notchling"),
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [tool])

    def test_preview_only_counts_in_the_same_sentence(self):
        self.assertEqual(self.offending(
            "Notchling Agent is a provider. Its sessions have a preview pane."), ["notchling"])
        self.assertEqual(self.offending(
            "Notchling Agent is a provider in preview."), [])
        self.assertEqual(self.offending(
            "Notchling Agent is still in preview as a provider."), [])

    def test_an_internal_fragment_is_skipped(self):
        self.assertEqual(self.offending("Notchling Agent is a provider.", kind="internal"), [])
        self.assertEqual(self.offending("Notchling Agent is a provider.", kind="'Internal'"), [])

    def test_a_fragment_without_front_matter_is_still_read(self):
        self.assertEqual(preview.offenders("Notchling Agent is a provider.", {"notchling"}), ["notchling"])

    def test_the_gate_skips_an_internal_fragment_and_a_plain_sentence(self):
        base = {GAPS: gaps("antigravity session.remove")}
        self.assertEqual(self.reasons(base, {
            "changes/a.md": "---\nkind: internal\n---\nAntigravity is a provider.\n",
            "changes/b.md": fragment("Fixed a crash switching provider accounts in Antigravity."),
        }), [])


if __name__ == "__main__":
    unittest.main()
