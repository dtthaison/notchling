import io
import json
import unittest
from contextlib import redirect_stdout
from unittest import mock

from guard.__main__ import main
from guard.changes import diff
from guard.gate import (SUMMARY_MAX, Decision, decide, decorate, post_status, post_tier_status,
                        tier_guard_reasons)
from guard.tier import T1, Verdict
from tests.helpers import commit, head_of, make_repo

H = "a" * 40
SHADOW = " · tier T1 (shadow)"
GAPS = "crates/engine/src/contract/gaps.json"
STORE = "crates/core/src/store.rs"
ZONES = json.dumps({"auto": ["crates/transcript/src/search/**"], "new_files_only": []})


def verdict(tier=T1, reasons=("T1 CODE: build.sh",)):
    return Verdict(tier, list(reasons), 1, 1, 1, "built-in")


class DecorateTests(unittest.TestCase):
    def test_decorate_keeps_the_verdict_and_appends_the_tier(self):
        d = Decision(False, "Needs the maintainer: ZONE: a", ["ZONE: a"])
        self.assertEqual(decorate(d, verdict()), Decision(False, "Needs the maintainer: ZONE: a" + SHADOW, ["ZONE: a"]))
        p = Decision(True, "Nothing protected", [])
        self.assertEqual(decorate(p, verdict()), Decision(True, "Nothing protected" + SHADOW, []))

    def test_decorate_fits_a_long_summary_in_140_characters(self):
        out = decorate(Decision(False, "x" * 140, ["d"]), verdict())
        self.assertEqual(len(out.summary), SUMMARY_MAX)
        self.assertTrue(out.summary.endswith("…" + SHADOW))
        self.assertFalse(out.passed)
        self.assertEqual(out.details, ["d"])

    def test_decorate_a_summary_that_barely_fits_is_not_cut(self):
        room = SUMMARY_MAX - len(SHADOW)
        out = decorate(Decision(True, "y" * room, []), verdict())
        self.assertEqual(out.summary, "y" * room + SHADOW)

    def test_decide_is_unchanged(self):
        self.assertEqual(decide([], [], H), Decision(True, "Nothing protected", []))
        self.assertEqual(decide(["ZONE: a"], [], H),
                         Decision(False, "Needs the maintainer: ZONE: a", ["ZONE: a"]))
        self.assertEqual(decide(["ZONE: a", "ZONE: b"], [], H).summary, "Needs the maintainer: ZONE: a (+1 more)")


class PostTests(unittest.TestCase):
    def test_both_statuses_go_through_one_helper(self):
        calls = []
        with mock.patch("guard.gate._post", lambda *a: calls.append(a)):
            post_status(H, Decision(True, "ok"), "http://x")
            post_status(H, Decision(False, "no"))
            post_tier_status(H, verdict(), "http://x")
        self.assertEqual(calls, [
            (H, "success", "maintainer-gate", "ok", "http://x"),
            (H, "failure", "maintainer-gate", "no", None),
            (H, "success", "delivery-tier", "T1 (shadow): CODE: build.sh", "http://x"),
        ])


class GateTierCliTests(unittest.TestCase):
    def run_cli(self, argv):
        out = io.StringIO()
        with redirect_stdout(out):
            code = main(argv)
        return code, out.getvalue()

    def repo_with(self, change, extra=None):
        files = {"tools/guard/zones.json": ZONES, "build.sh": "echo 1\n",
                 "crates/transcript/src/search/S.swift": "let a = 1\n"}
        files.update(extra or {})
        repo = make_repo(files)
        base = head_of(repo)
        commit(repo, change)
        return repo, base, head_of(repo)

    def gate(self, repo, base, head, *more):
        return self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head, *more])

    def test_a_protected_change_still_fails_and_shows_the_tier(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"})
        code, out = self.gate(repo, base, head)
        lines = out.splitlines()
        self.assertEqual(code, 1)
        self.assertEqual(lines, ["ZONE: build.sh", "TIER T1 (shadow)", "  T1 CODE: build.sh",
                                 "FAIL Needs the maintainer: ZONE: build.sh" + SHADOW])

    def test_an_allowed_change_still_passes_and_shows_the_tier(self):
        repo, base, head = self.repo_with({"crates/transcript/src/search/S.swift": "let a = 2\n"})
        code, out = self.gate(repo, base, head)
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[-1], "PASS Nothing protected" + SHADOW)
        self.assertIn("TIER T1 (shadow)", out)

    def test_docs_only_reports_t0(self):
        repo, base, head = self.repo_with({"docs/a.md": "x\n"})
        code, out = self.gate(repo, base, head)
        self.assertEqual(code, 1)
        self.assertIn("TIER T0 (shadow)", out)
        self.assertIn("  only T0 paths and new tests (1 lines)", out)

    def test_a_shadow_error_changes_nothing_else(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"})
        with mock.patch("guard.gate.tier.assess", side_effect=RuntimeError("boom")):
            code, out = self.gate(repo, base, head)
        self.assertEqual(code, 1)
        self.assertEqual(out.splitlines(), ["ZONE: build.sh", "TIER unknown (shadow error: RuntimeError)",
                                            "FAIL Needs the maintainer: ZONE: build.sh"])

    def test_a_shadow_error_on_a_passing_change_still_passes(self):
        repo, base, head = self.repo_with({"crates/transcript/src/search/S.swift": "let a = 2\n"})
        with mock.patch("guard.gate.tier.assess", side_effect=ValueError("boom")):
            code, out = self.gate(repo, base, head)
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[-1], "PASS Nothing protected")

    def test_posting_sends_the_gate_status_with_the_suffix_and_the_tier_status(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"})
        calls = []
        with mock.patch("guard.gate._post", lambda *a: calls.append(a)):
            code, out = self.gate(repo, base, head, "--post", "--target-url", "http://run")
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[0][:3], (head, "failure", "maintainer-gate"))
        self.assertEqual(calls[0][3], "Needs the maintainer: ZONE: build.sh" + SHADOW)
        self.assertEqual(calls[1][:3], (head, "success", "delivery-tier"))
        self.assertEqual(calls[1][3], "T1 (shadow): CODE: build.sh")
        self.assertEqual((calls[0][4], calls[1][4]), ("http://run", "http://run"))

    def test_a_failing_tier_post_never_fails_the_job(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"})
        calls = []

        def post(sha, state, context, description, url):
            calls.append(context)
            if context == "delivery-tier":
                raise RuntimeError("gh is down")

        with mock.patch("guard.gate._post", post):
            code, out = self.gate(repo, base, head, "--post")
        self.assertEqual(code, 0)
        self.assertEqual(calls, ["maintainer-gate", "delivery-tier"])
        self.assertIn("warning: the delivery-tier status was not posted (RuntimeError)", out)

    def test_a_shadow_error_posts_only_the_original_status(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"})
        calls = []
        with mock.patch("guard.gate._post", lambda *a: calls.append(a)), \
                mock.patch("guard.gate.tier.assess", side_effect=RuntimeError("boom")):
            code, _ = self.gate(repo, base, head, "--post")
        self.assertEqual(code, 0)
        self.assertEqual([c[2:4] for c in calls], [("maintainer-gate", "Needs the maintainer: ZONE: build.sh")])

    def test_the_rules_come_from_the_named_ref(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"}, {".notchling/delivery.json": "{ bad"})
        code, out = self.gate(repo, base, head, "--rules-ref", base)
        self.assertEqual(code, 1)
        self.assertIn("TIER T2 (shadow)", out)
        self.assertIn("  T2 DELIVERY-CONFIG: ", out)
        self.assertIn("FAIL Needs the maintainer: ZONE: build.sh" + " · tier T2 (shadow)", out)

    def test_without_a_rules_ref_the_built_in_rules_apply(self):
        repo, base, head = self.repo_with({"build.sh": "echo 2\n"}, {".notchling/delivery.json": "{ bad"})
        self.assertIn("TIER T1 (shadow)", self.gate(repo, base, head)[1])

    def test_the_verdict_reasons_are_not_counted_twice(self):
        repo = make_repo({"tools/guard/zones.json": ZONES,
                          STORE: "const SCHEMA: i64 = 1;\nCREATE TABLE a (x);\n",
                          GAPS: json.dumps({"entries": ["a"]})})
        base = head_of(repo)
        head = commit(repo, {STORE: "const SCHEMA: i64 = 1;\nCREATE TABLE b (x);\n",
                             GAPS: json.dumps({"entries": ["a", "b"]})})
        code, out = self.gate(repo, base, head)
        starts = [l.split(":")[0] for l in out.splitlines() if not l.startswith((" ", "TIER", "FAIL", "PASS"))]
        self.assertEqual(code, 1)
        self.assertEqual(starts.count("GUARD-SCHEMA-BUMP"), 1)
        self.assertEqual(starts.count("GUARD-PROVIDER-GAPS"), 1)

    def test_tier_guard_reasons_hold_the_non_zone_checks(self):
        repo = make_repo({STORE: "const SCHEMA: i64 = 1;\nCREATE TABLE a (x);\n",
                          GAPS: json.dumps({"entries": ["a"]})})
        base = head_of(repo)
        head = commit(repo, {STORE: "const SCHEMA: i64 = 1;\nCREATE TABLE b (x);\n",
                             GAPS: json.dumps({"entries": ["a", "b"]})})
        reasons = tier_guard_reasons(repo, base, head, diff(repo, base, head))
        self.assertEqual(sorted(r.split(":")[0] for r in reasons), ["GUARD-PROVIDER-GAPS", "GUARD-SCHEMA-BUMP"])

    def test_tier_guard_reasons_are_empty_for_a_clean_change(self):
        repo = make_repo({"docs/a.md": "1\n"})
        base = head_of(repo)
        head = commit(repo, {"docs/a.md": "2\n"})
        self.assertEqual(tier_guard_reasons(repo, base, head, diff(repo, base, head)), [])


if __name__ == "__main__":
    unittest.main()
