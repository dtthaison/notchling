import io
import json
import re
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

from guard import tier
from guard.__main__ import main
from tests.helpers import commit, head_of, make_repo

ROOT = Path(__file__).resolve().parents[3]
ZONES = json.dumps({"auto": ["docs/**", "crates/app/**"], "new_files_only": []})
TEST_BASE = "#[test]\nfn t() {\n    assert_eq!(1, 1);\n    assert_eq!(2, 2);\n}\n"
TEST_HEAD = "#[test]\nfn t() {\n    assert_eq!(1, 1);\n}\n"
LIST_LINE = re.compile(r"^[0-9a-f]{8} (T0|T1|T2|error) \d+ \d+ .+$")


def run_cli(argv):
    out = io.StringIO()
    with redirect_stdout(out):
        code = main(argv)
    return code, out.getvalue()


def replay_repo():
    repo = make_repo({"tools/guard/zones.json": ZONES, "docs/a.md": "1\n", "crates/app/src/a.rs": "fn a() {}\n",
                      ".github/workflows/x.yml": "a: 1\n", "crates/engine/tests/t.rs": TEST_BASE})
    shas = [commit(repo, {"docs/a.md": "2\n"}, "docs only"),
            commit(repo, {"crates/app/src/a.rs": "fn a() { 1; }\n"}, "code"),
            commit(repo, {".github/workflows/x.yml": "a: 2\n"}, "workflow"),
            commit(repo, {"crates/engine/tests/t.rs": TEST_HEAD}, "weaker test")]
    return repo, shas


class TierCommandTests(unittest.TestCase):
    def repo(self, files=None):
        repo = make_repo(files or {"docs/a.md": "1\n", "crates/app/src/a.rs": "fn a() {}\n"})
        base = head_of(repo)
        return repo, base

    def test_text_output(self):
        repo, base = self.repo()
        head = commit(repo, {"docs/a.md": "2\n"})
        code, out = run_cli(["tier", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines(), ["T0", "  only T0 paths and new tests (2 lines)",
                                            "lines 2, files 1, commits 1"])

    def test_text_output_for_t2_still_exits_zero(self):
        repo, base = self.repo()
        head = commit(repo, {".github/a.yml": "a: 1\n"})
        code, out = run_cli(["tier", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines()[:2], ["T2", "  T2 FLOOR: .github/a.yml"])

    def test_json_output(self):
        repo, base = self.repo()
        head = commit(repo, {"crates/app/src/a.rs": "fn a() { 1; }\n"})
        code, out = run_cli(["tier", "--repo", str(repo), "--base", base, "--head", head, "--json"])
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out), {"tier": "T1", "reasons": ["T1 CODE: crates/app/src/a.rs"], "lines": 2,
                                           "files": 1, "commits": 1, "rulesSource": "built-in", "shadow": True})

    def test_rules_ref_reads_the_config_of_that_ref(self):
        repo, base = self.repo({"docs/a.md": "1\n", ".notchling/delivery.json": "{ bad"})
        head = commit(repo, {"docs/a.md": "2\n"})
        code, out = run_cli(["tier", "--repo", str(repo), "--base", base, "--head", head, "--rules-ref", "main",
                             "--json"])
        data = json.loads(out)
        self.assertEqual((code, data["tier"], data["rulesSource"]), (0, "T2", "main"))
        self.assertTrue(data["reasons"][0].startswith("T2 DELIVERY-CONFIG: "))

    def test_several_commits_count(self):
        repo, base = self.repo()
        for n in range(4):
            head = commit(repo, {"docs/a.md": f"n{n}\n"})
        _, out = run_cli(["tier", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(out.splitlines(), ["T2", "  T2 COMMITS: 4 commits", "lines 2, files 1, commits 4"])


class TierReplayTests(unittest.TestCase):
    def replay(self, repo, *more):
        return run_cli(["tier-replay", "--repo", str(repo), "--ref", "main", *more])

    def test_counts_per_tier_in_json(self):
        repo, _ = replay_repo()
        code, out = self.replay(repo, "--count", "10", "--json")
        data = json.loads(out)
        self.assertEqual(code, 0)
        self.assertEqual(data["commits"], 4)
        self.assertEqual(data["mixAll"], {"T0": 1, "T1": 1, "T2": 2, "error": 0})
        self.assertEqual(data["mixSmall"], {"T0": 1, "T1": 1, "T2": 2})
        self.assertEqual(data["smallCommits"], 4)
        self.assertEqual((data["gateProtects"], data["gateTotal"]), (2, 4))
        self.assertEqual({r["rule"]: r["count"] for r in data["t2Rules"]},
                         {"FLOOR": 1, "WEAK-ASSERT-REMOVED": 1})
        self.assertEqual(data["t2OnlyBySize"], 0)
        self.assertEqual(data["errors"], [])
        self.assertEqual((data["ref"], data["rulesSource"]), ("main", "built-in"))
        self.assertNotIn("list", data)

    def test_json_keys(self):
        repo, _ = replay_repo()
        data = json.loads(self.replay(repo, "--json")[1])
        self.assertEqual(sorted(data), sorted(["ref", "rulesSource", "commits", "mixAll", "smallLines",
                                               "smallCommits", "mixSmall", "gateProtects", "gateTotal", "t2Rules",
                                               "t2OnlyBySize", "errors"]))

    def test_list_prints_one_line_per_commit_newest_first(self):
        repo, shas = replay_repo()
        code, out = self.replay(repo, "--list")
        lines = out.splitlines()
        self.assertEqual(code, 0)
        self.assertEqual(lines, [f"{shas[3][:8]} T2 1 1 weaker test", f"{shas[2][:8]} T2 2 1 workflow",
                                 f"{shas[1][:8]} T1 2 1 code", f"{shas[0][:8]} T0 2 1 docs only"])
        self.assertTrue(all(LIST_LINE.match(l) for l in lines))

    def test_list_with_json_adds_the_rows(self):
        repo, shas = replay_repo()
        data = json.loads(self.replay(repo, "--list", "--json")[1])
        self.assertEqual([r["tier"] for r in data["list"]], ["T2", "T2", "T1", "T0"])
        self.assertEqual(data["list"][0]["sha"], shas[3])

    def test_text_report(self):
        repo, _ = replay_repo()
        code, out = self.replay(repo)
        self.assertEqual(code, 0)
        self.assertIn("4 first-parent commits on main", out)
        self.assertIn("all commits (4)", out)
        self.assertIn("commits of at most 400 lines (4)", out)
        self.assertIn("today's gate protects 2 of 4", out)
        self.assertIn("T2 reasons by rule", out)
        self.assertIn("FLOOR", out)
        self.assertIn("T2 only by size: 0", out)

    def test_count_limits_the_window(self):
        repo, _ = replay_repo()
        self.assertEqual(json.loads(self.replay(repo, "--count", "2", "--json")[1])["commits"], 2)

    def test_since_selects_by_date(self):
        repo, _ = replay_repo()
        self.assertEqual(json.loads(self.replay(repo, "--since", "2000-01-01", "--json")[1])["commits"], 4)

    def test_the_root_commit_is_skipped(self):
        repo = make_repo({"docs/a.md": "1\n"})
        data = json.loads(self.replay(repo, "--json")[1])
        self.assertEqual(data["commits"], 0)

    def test_an_erroring_commit_does_not_abort_the_run(self):
        repo, shas = replay_repo()
        real = tier.assess

        def flaky(repo_, base, head, rules, changes=None, commits=None, merges=None, guard_reasons=None):
            if head == shas[1]:
                raise RuntimeError("boom")
            return real(repo_, base, head, rules, changes, commits, merges, guard_reasons)

        with mock.patch("guard.tier.assess", flaky):
            data = json.loads(self.replay(repo, "--json")[1])
            _, text = self.replay(repo)
            _, listing = self.replay(repo, "--list")
        self.assertEqual(data["commits"], 4)
        self.assertEqual(data["mixAll"], {"T0": 1, "T1": 0, "T2": 2, "error": 1})
        self.assertEqual(data["gateTotal"], 3)
        self.assertEqual(data["errors"], [{"sha": shas[1], "error": "RuntimeError: boom"}])
        self.assertIn(f"error {shas[1][:8]}: RuntimeError: boom", text)
        self.assertIn(f"{shas[1][:8]} error 0 0 code", listing)

    def test_rules_ref_applies_to_every_commit(self):
        repo = make_repo({"docs/a.md": "1\n", ".notchling/delivery.json": "{ bad"})
        commit(repo, {"docs/a.md": "2\n"})
        commit(repo, {"docs/a.md": "3\n"})
        data = json.loads(self.replay(repo, "--rules-ref", "main", "--json")[1])
        self.assertEqual(data["mixAll"]["T2"], 2)
        self.assertEqual(data["rulesSource"], "main")
        self.assertEqual(data["t2Rules"], [{"rule": "DELIVERY-CONFIG", "count": 2}])

    def test_a_large_commit_is_t2_only_by_size_and_leaves_the_small_mix(self):
        repo = make_repo({"crates/app/src/a.rs": "fn a() {}\n"})
        commit(repo, {"crates/app/src/a.rs": "".join(f"let a{i} = 1;\n" for i in range(450))}, "big")
        data = json.loads(self.replay(repo, "--json")[1])
        self.assertEqual(data["mixAll"]["T2"], 1)
        self.assertEqual(data["t2OnlyBySize"], 1)
        self.assertEqual(data["smallCommits"], 0)
        self.assertEqual(data["mixSmall"], {"T0": 0, "T1": 0, "T2": 0})

    def test_a_bad_ref_is_refused(self):
        repo, _ = replay_repo()
        with self.assertRaises(ValueError):
            run_cli(["tier-replay", "--repo", str(repo), "--ref=--all"])

    def test_the_shell_script_runs_the_command(self):
        text = (ROOT / "tools/delivery-tier-replay.sh").read_text()
        self.assertTrue(text.startswith("#!/bin/sh\nset -eu\n"))
        self.assertIn("PYTHONPATH=tools/guard exec python3 -m guard tier-replay", text)


if __name__ == "__main__":
    unittest.main()
