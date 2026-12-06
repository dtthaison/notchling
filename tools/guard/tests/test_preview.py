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

    def test_a_fragment_that_does_not_name_the_tool_passes(self):
        base = {GAPS: gaps("notchling session.new")}
        self.assertEqual(self.reasons(base, {"changes/agent.md": fragment(
            "Sessions show their endpoint on the row.")}), [])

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

    def test_a_feature_naming_a_preview_tool_without_the_word_is_flagged(self):
        for text, tool in (
            ("Antigravity is a provider.", "antigravity"),
            ("Notchling Agent is now\na provider.", "notchling"),
            ("Notchling\nAgent is now a provider.", "notchling"),
            ("`Notchling Agent` is now a provider.", "notchling"),
            ("Antigravity is now a `provider`.", "antigravity"),
            ("Notchling Agent is now a provider across macOS and iOS.", "notchling"),
            ("Made Notchling Agent a full provider.", "notchling"),
            ("Promoted Antigravity to a provider.", "antigravity"),
            ("Antigravity is now fully supported on Apple Silicon.", "antigravity"),
            ("NOTCHLING'S OWN AGENT is ready.", "notchling"),
            ("Added legacy-agy support.", "antigravity"),
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [tool])

    def test_every_named_preview_tool_is_reported(self):
        self.assertEqual(self.offending(
            "Notchling Agent is now a provider like Claude Code, Codex and Antigravity."),
            ["antigravity", "notchling"])

    def test_the_word_preview_anywhere_in_the_fragment_passes(self):
        for text in (
            "Notchling Agent is a provider in preview.",
            "Notchling Agent is now a provider.\nIt is a Preview.",
            "Notchling Agent is now a PREVIEW provider.",
            "Antigravity sessions are in preview.",
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [])

    def test_a_fragment_that_names_no_preview_tool_passes(self):
        for text in (
            "Fixed a crash when switching provider accounts.",
            "Claude Code is now a provider with lanes.",
            "Notchling now supports Codex as a provider.",
            "Notchling shows endpoints on the row.",
            "The legacy_agy helper was removed.",
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [])

    def test_fix_and_internal_fragments_are_skipped(self):
        for kind in ("fix", "internal"):
            with self.subTest(kind=kind):
                self.assertEqual(self.offending("Notchling Agent is a provider.", kind=kind), [])

    def test_breaking_and_unknown_kinds_are_checked(self):
        for kind in ("breaking", "feature", "Fix", "'internal'"):
            with self.subTest(kind=kind):
                self.assertEqual(self.offending("Notchling Agent is a provider.", kind=kind), ["notchling"])

    def test_only_the_whole_word_preview_counts(self):
        for text in (
            "Antigravity is a full provider (see earlier previews).",
            "Antigravity provider mode was previewed in Beta 1.",
            "Antigravity is a provider; set preview_mode to off.",
            "Antigravity is a provider, unlike the old nonpreview build.",
        ):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), ["antigravity"])
        for text in ("Antigravity is a preview-only provider.", "Antigravity (Preview) is a provider."):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), [])

    def test_front_matter_is_read_as_the_release_tool_reads_it(self):
        for text in (
            "--- \nkind: fix\n---\nAntigravity is a provider.\n",
            "---\n  kind: internal\n--- \nAntigravity is a provider.\n",
            "---\r\nkind: fix\r\n---\r\nAntigravity is a provider.\r\n",
            "---\n\nkind:   fix\n\n---\nAntigravity is a provider.\n",
        ):
            with self.subTest(text=text):
                self.assertEqual(preview.offenders(text, {"antigravity"}), [])
        for text in (
            "---\n---\nAntigravity is a provider.\n",
            "--- \nkind: feature\n---\nAntigravity is a provider.\n",
        ):
            with self.subTest(text=text):
                self.assertEqual(preview.offenders(text, {"antigravity"}), ["antigravity"])

    def test_a_typographic_apostrophe_still_names_the_agent(self):
        for text in ("Notchling\u2019s agent is a provider.", "Notchling\u2019s own agent is ready."):
            with self.subTest(text=text):
                self.assertEqual(self.offending(text), ["notchling"])

    def test_a_fragment_without_front_matter_is_still_read(self):
        self.assertEqual(preview.offenders("Notchling Agent is a provider.", {"notchling"}), ["notchling"])

    def test_the_gate_flags_a_feature_and_skips_a_fix(self):
        base = {GAPS: gaps("antigravity session.remove")}
        reasons = self.reasons(base, {
            "changes/a.md": "---\nkind: internal\n---\nAntigravity is a provider.\n",
            "changes/b.md": "---\nkind: fix\n---\nFixed a crash in Antigravity.\n",
            "changes/c.md": fragment("Antigravity sessions refresh faster."),
            "changes/d.md": fragment("Antigravity is listed in preview."),
        })
        self.assertEqual(len(reasons), 1)
        self.assertIn("changes/c.md", reasons[0])


if __name__ == "__main__":
    unittest.main()
