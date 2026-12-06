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


if __name__ == "__main__":
    unittest.main()
