import io
import json
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

from guard.__main__ import main
from guard.changes import Change, diff
from guard import agentpaths, gate, preview, schema
from guard.gate import (MAINTAINERS, PROVIDER_FILES, added_paths, approval_commits, approved_head,
                        baseline_reasons, carried, case_collisions, checkin_groups, collision_reasons, decide,
                        flagged_paths, guarded_paths, needs_maintainer)
from guard.lint import BASELINE
from guard.zones import Zones
from tests.helpers import ENV, commit, git, head_of, make_repo, move, write

H = "a" * 40
R = ["ZONE: build.sh"]
Z = Zones(("crates/transcript/src/search/**",), ("apps/flutter/test/**",))


def rev(login, state, commit_id, t=1):
    return {"user": {"login": login}, "state": state, "commit_id": commit_id,
            "submitted_at": f"2026-11-07T10:00:0{t}Z"}


class DecideTests(unittest.TestCase):
    def test_decide_nothing_protected(self):
        d = decide([], [], H)
        self.assertTrue(d.passed)
        self.assertEqual(d.summary, "Nothing protected")

    def test_decide_needs_maintainer(self):
        d = decide(["ZONE: build.sh"], [], H)
        self.assertFalse(d.passed)
        self.assertEqual(d.summary, "Needs the maintainer: ZONE: build.sh")

    def test_decide_more_reasons_counted(self):
        self.assertEqual(decide(["ZONE: a", "ZONE: b", "CAP-PTY: c"], [], H).summary,
                         "Needs the maintainer: ZONE: a (+2 more)")

    def test_decide_approved_head(self):
        d = decide(R, [rev("dtthaison", "APPROVED", H)], H)
        self.assertTrue(d.passed)
        self.assertEqual(d.summary, "Approved by the maintainer at aaaaaaa")

    def test_decide_old_approval(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", "old")], H).passed)

    def test_decide_later_changes_requested(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", H, t=1),
                                    rev("dtthaison", "CHANGES_REQUESTED", H, t=2)], H).passed)

    def test_decide_reviews_out_of_order(self):
        self.assertFalse(decide(R, [rev("dtthaison", "CHANGES_REQUESTED", H, t=2),
                                    rev("dtthaison", "APPROVED", H, t=1)], H).passed)

    def test_decide_comment_after_approval_keeps_it(self):
        self.assertTrue(decide(R, [rev("dtthaison", "APPROVED", H, t=1),
                                   rev("dtthaison", "COMMENTED", H, t=2)], H).passed)

    def test_decide_other_approver(self):
        self.assertFalse(decide(R, [rev("TrietKun", "APPROVED", H)], H).passed)

    def test_decide_deleted_user(self):
        self.assertFalse(decide(R, [{"user": None, "state": "APPROVED", "commit_id": H,
                                     "submitted_at": "2026-11-07T10:00:01Z"}], H).passed)

    def test_approved_head_maintainers(self):
        self.assertEqual(MAINTAINERS, frozenset({"dtthaison"}))
        self.assertTrue(approved_head([rev("TrietKun", "APPROVED", H)], H, frozenset({"TrietKun"})))

    def test_decide_dismissed_changes_request_does_not_revive_older_approval(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", H, t=1),
                                    rev("dtthaison", "CHANGES_REQUESTED", H, t=2),
                                    rev("dtthaison", "DISMISSED", H, t=3)], H).passed)

    def test_decide_dismissal_after_approval_blocks(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", H, t=1),
                                    rev("dtthaison", "DISMISSED", H, t=2)], H).passed)

    def test_decide_new_approval_after_dismissal_passes(self):
        self.assertTrue(decide(R, [rev("dtthaison", "DISMISSED", H, t=1),
                                   rev("dtthaison", "APPROVED", H, t=2)], H).passed)

    def test_decide_dismissed_approval_alone_fails(self):
        self.assertFalse(decide(R, [rev("dtthaison", "DISMISSED", H)], H).passed)

    def test_decide_dismissed_by_one_maintainer_leaves_the_other(self):
        both = frozenset({"a", "b"})
        self.assertTrue(approved_head([rev("a", "APPROVED", H, t=1), rev("b", "DISMISSED", H, t=2)], H, both))
        self.assertFalse(approved_head([rev("a", "DISMISSED", H, t=2), rev("b", "DISMISSED", H, t=1)], H, both))

    def test_decide_comment_after_dismissal_changes_nothing(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", H, t=1),
                                    rev("dtthaison", "DISMISSED", H, t=2),
                                    rev("dtthaison", "COMMENTED", H, t=3)], H).passed)

    def test_summary_fits_status(self):
        self.assertLessEqual(len(decide(["ZONE: " + "x" * 300], [], H).summary), 140)


class NeedsMaintainerTests(unittest.TestCase):
    def test_needs_maintainer_combines(self):
        repo = make_repo({"build.sh": "echo 1\n", "crates/transcript/src/search/S.swift": "let a = 1\n"})
        base = head_of(repo)
        commit(repo, {"build.sh": "echo 2\n", "crates/transcript/src/search/S.swift": "let p = Process()\n"})
        changes = diff(repo, base, head_of(repo))
        self.assertEqual(sorted(r.split(":")[0] for r in needs_maintainer(changes, Z)), ["CAP-PROCESS", "ZONE"])

    def test_needs_maintainer_weakening(self):
        repo = make_repo({"apps/flutter/test/A.swift": "func testA() {}\n"})
        base = head_of(repo)
        commit(repo, {"apps/flutter/test/A.swift": "func testA() { #[ignore] }\n"})
        reasons = needs_maintainer(diff(repo, base, head_of(repo)), Z)
        self.assertIn("WEAK-TEST-EDIT", [r.split(":")[0] for r in reasons])

    def test_zone_only_change_is_clean(self):
        repo = make_repo({"crates/transcript/src/search/S.swift": "let a = 1\n"})
        base = head_of(repo)
        commit(repo, {"crates/transcript/src/search/S.swift": "let a = 2\n"})
        self.assertEqual(needs_maintainer(diff(repo, base, head_of(repo)), Z), [])


def commit_exact(repo, files):
    git(repo, "config", "core.ignorecase", "false")
    for path, text in files.items():
        blob = subprocess.run(["git", "-C", str(repo), "hash-object", "-w", "--stdin"], input=text.encode(),
                              check=True, capture_output=True, env=ENV).stdout.decode().strip()
        git(repo, "update-index", "--add", "--cacheinfo", f"100644,{blob},{path}")
    git(repo, "commit", "-q", "-m", "case")
    return head_of(repo)


class CaseCollisionTests(unittest.TestCase):

    def test_file_beside_a_file_of_another_case(self):
        self.assertEqual(case_collisions(["apps/flutter/test/chattests.swift"],
                                         ["apps/flutter/test/ChatTests.swift"]),
                         ["CASE-COLLISION: apps/flutter/test/chattests.swift vs apps/flutter/test/ChatTests.swift"])

    def test_normalization_counts(self):
        self.assertEqual(case_collisions(["docs/cafe\u0301.md"], ["docs/caf\u00e9.md"]),
                         ["CASE-COLLISION: docs/cafe\u0301.md vs docs/caf\u00e9.md"])
        self.assertEqual(len(case_collisions(["docs/CAFE\u0301.md"], ["docs/caf\u00e9.md"])), 1)

    def test_protected_folder_of_another_case(self):
        self.assertEqual(case_collisions(["docs/Decisions/x.md"], ["docs/decisions/0001.md"]),
                         ["CASE-COLLISION: docs/Decisions/x.md vs docs/decisions/"])
        self.assertEqual(case_collisions(["apps/flutter/lib/features/Pairing/pair.dart"],
                                         ["apps/flutter/lib/features/pairing/keys.dart"]),
                         ["CASE-COLLISION: apps/flutter/lib/features/Pairing/pair.dart vs apps/flutter/lib/features/pairing/"])

    def test_file_named_like_a_folder(self):
        self.assertEqual(len(case_collisions(["Docs"], ["docs/a.md"])), 1)
        self.assertEqual(len(case_collisions(["docs/Sub/a.md"], ["docs/sub"])), 1)

    def test_two_new_paths_that_collide_with_each_other(self):
        tree = ["a/B.md", "a/b.md"]
        self.assertEqual(len(case_collisions(tree, tree)), 2)

    def test_unrelated_paths_are_fine(self):
        self.assertEqual(case_collisions(["docs/new.md", "docs/sub/new.md"],
                                         ["docs/old.md", "docs/sub/old.md", "apps/flutter/test/A.swift"]), [])

    def test_a_path_is_not_its_own_collision(self):
        self.assertEqual(case_collisions(["docs/a.md"], ["docs/a.md"]), [])

    def test_added_paths_are_new_names_only(self):
        changes = [Change("a.md", "A"), Change("b.md", "M"), Change("c.md", "D"), Change("e.md", "R", "d.md")]
        self.assertEqual(added_paths(changes), ["a.md", "e.md"])

    def test_zone_folded_reasons_in_needs_maintainer(self):
        z = Zones(("docs/**", "!docs/decisions/**"), ())
        reasons = needs_maintainer([Change("docs/Decisions/x.md", "A"), Change("docs/ok.md", "A")], z)
        self.assertEqual([r.split(":")[0] for r in reasons], ["CASE-COLLISION"])
        self.assertIn("docs/Decisions/x.md", reasons[0])

    def test_attack_test_file_beside_an_existing_one(self):
        repo = make_repo({"apps/flutter/test/ChatTests.swift": "final class ChatTests {}\n"})
        base = head_of(repo)
        head = commit_exact(repo, {"apps/flutter/test/chattests.swift": "final class ChatTests {}\n"})
        reasons = collision_reasons(repo, base, head, diff(repo, base, head))
        self.assertEqual(reasons, ["CASE-COLLISION: apps/flutter/test/chattests.swift vs "
                                   "apps/flutter/test/ChatTests.swift"])

    def test_attack_two_new_files_in_one_pr(self):
        repo = make_repo({"README.md": "x\n"})
        base = head_of(repo)
        head = commit_exact(repo, {"apps/flutter/test/A/Same.swift": "a\n", "apps/flutter/test/A/same.swift": "b\n"})
        reasons = collision_reasons(repo, base, head, diff(repo, base, head))
        self.assertEqual(len(reasons), 2)
        self.assertTrue(all(r.startswith("CASE-COLLISION: apps/flutter/test/A/") for r in reasons))

    def test_attack_protected_folder_in_the_base_tree(self):
        repo = make_repo({"docs/decisions/0001.md": "x\n", "docs/chat.md": "x\n"})
        base = head_of(repo)
        head = commit_exact(repo, {"docs/Decisions/0002.md": "y\n"})
        reasons = collision_reasons(repo, base, head, diff(repo, base, head))
        self.assertEqual(reasons, ["CASE-COLLISION: docs/Decisions/0002.md vs docs/decisions/"])

    def test_clean_pr_has_no_collisions(self):
        repo = make_repo({"docs/a.md": "x\n", "apps/flutter/test/T.swift": "x\n"})
        base = head_of(repo)
        head = commit(repo, {"docs/b.md": "y\n", "docs/sub/c.md": "z\n"})
        self.assertEqual(collision_reasons(repo, base, head, diff(repo, base, head)), [])


class BaselineTests(unittest.TestCase):
    PATH = str(BASELINE)

    def baseline(self, *entries):
        return json.dumps({"entries": list(entries)})

    def reasons(self, base_entries, head_content):
        repo = make_repo({self.PATH: self.baseline(*base_entries)})
        base = head_of(repo)
        head = commit(repo, {self.PATH: head_content})
        return baseline_reasons(repo, base, head)

    def test_grown_baseline_is_a_reason(self):
        reasons = self.reasons(["A|a.swift|x"], self.baseline("A|a.swift|x", "B|b.swift|y"))
        self.assertEqual(len(reasons), 1)
        self.assertTrue(reasons[0].startswith("GUARD-BASELINE:"))
        self.assertIn("1 ", reasons[0])
        self.assertIn("B|b.swift|y", reasons[0])

    def test_shrunk_baseline_is_fine(self):
        self.assertEqual(self.reasons(["A|a|x", "B|b|y"], self.baseline("A|a|x")), [])

    def test_equal_baseline_is_fine(self):
        self.assertEqual(self.reasons(["A|a|x", "B|b|y"], self.baseline("B|b|y", "A|a|x")), [])

    def test_duplicate_entry_added_is_growth(self):
        reasons = self.reasons(["A|a|x"], self.baseline("A|a|x", "A|a|x"))
        self.assertEqual(len(reasons), 1)
        self.assertTrue(reasons[0].startswith("GUARD-BASELINE:"))

    def test_invalid_json_at_head_is_a_reason(self):
        reasons = self.reasons(["A|a|x"], "{ not json")
        self.assertEqual(len(reasons), 1)
        self.assertTrue(reasons[0].startswith("GUARD-BASELINE:"))

    def test_file_added_fresh_with_entries_is_growth(self):
        repo = make_repo({"x": "1\n"})
        base = head_of(repo)
        head = commit(repo, {self.PATH: self.baseline("A|a|x")})
        self.assertEqual(len(baseline_reasons(repo, base, head)), 1)

    def test_missing_at_both_is_fine(self):
        repo = make_repo({"x": "1\n"})
        base = head_of(repo)
        head = commit(repo, {"y": "2\n"})
        self.assertEqual(baseline_reasons(repo, base, head), [])

    def test_deleted_at_head_is_fine(self):
        repo = make_repo({self.PATH: self.baseline("A|a|x")})
        base = head_of(repo)
        head = commit(repo, {self.PATH: None})
        self.assertEqual(baseline_reasons(repo, base, head), [])


class GateCliTests(unittest.TestCase):
    def run_cli(self, argv):
        out = io.StringIO()
        with redirect_stdout(out):
            code = main(argv)
        return code, out.getvalue()

    def repo_with_zones(self, change):
        zones = json.dumps({"auto": ["crates/transcript/src/search/**"], "new_files_only": []})
        repo = make_repo({"tools/guard/zones.json": zones, "build.sh": "echo 1\n",
                          "crates/transcript/src/search/S.swift": "let a = 1\n"})
        base = head_of(repo)
        commit(repo, change)
        return repo, base, head_of(repo)

    def test_cli_fails_on_protected(self):
        repo, base, head = self.repo_with_zones({"build.sh": "echo 2\n"})
        code, out = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(code, 1)
        self.assertIn("ZONE: build.sh", out)

    def test_cli_posting_exits_zero_and_posts_the_failure(self):
        repo, base, head = self.repo_with_zones({"build.sh": "echo 2\n"})
        posted = []
        with mock.patch("guard.gate.post_status", lambda sha, d, url=None: posted.append((sha, d.passed))), \
                mock.patch("guard.gate.post_tier_status"):
            code, out = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head, "--post"])
        self.assertEqual(code, 0)
        self.assertIn("FAIL Needs the maintainer", out)
        self.assertEqual(len(posted), 1)
        self.assertFalse(posted[0][1])

    def test_cli_passes_with_reviews_file(self):
        repo, base, head = self.repo_with_zones({"build.sh": "echo 2\n"})
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
            json.dump([rev("dtthaison", "APPROVED", head)], f)
        try:
            code, out = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head,
                                      "--reviews", f.name])
        finally:
            os.unlink(f.name)
        self.assertEqual(code, 0)
        self.assertIn("Approved by the maintainer", out)

    def test_cli_fails_on_case_collision(self):
        zones = json.dumps({"auto": ["apps/flutter/test/**"], "new_files_only": ["apps/flutter/test/**"]})
        repo = make_repo({"tools/guard/zones.json": zones, "apps/flutter/test/ChatTests.swift": "final class ChatTests {}\n"})
        base = head_of(repo)
        head = commit_exact(repo, {"apps/flutter/test/chattests.swift": "final class ChatTests {}\n"})
        code, out = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(code, 1)
        self.assertIn("CASE-COLLISION: apps/flutter/test/chattests.swift vs apps/flutter/test/ChatTests.swift", out)

    def test_cli_fails_on_protected_folder_that_differs_by_case(self):
        zones = json.dumps({"auto": ["docs/**", "!docs/decisions/**"], "new_files_only": []})
        repo = make_repo({"tools/guard/zones.json": zones, "docs/a.md": "x\n"})
        base = head_of(repo)
        head = commit(repo, {"docs/Decisions/0001.md": "x\n"})
        code, out = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head])
        self.assertEqual(code, 1)
        self.assertIn("CASE-COLLISION: docs/Decisions/0001.md", out)

    def test_cli_case_collision_passes_with_approval(self):
        zones = json.dumps({"auto": ["apps/flutter/test/**"], "new_files_only": ["apps/flutter/test/**"]})
        repo = make_repo({"tools/guard/zones.json": zones, "apps/flutter/test/ChatTests.swift": "final class ChatTests {}\n"})
        base = head_of(repo)
        head = commit_exact(repo, {"apps/flutter/test/chattests.swift": "final class ChatTests {}\n"})
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
            json.dump([rev("dtthaison", "APPROVED", head)], f)
        try:
            code, _ = self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head, "--reviews", f.name])
        finally:
            os.unlink(f.name)
        self.assertEqual(code, 0)

    def test_cli_passes_zone_only(self):
        repo, base, head = self.repo_with_zones({"crates/transcript/src/search/S.swift": "let a = 2\n"})
        self.assertEqual(self.run_cli(["gate", "--repo", str(repo), "--base", base, "--head", head])[0], 0)


class CarriedApprovalTests(unittest.TestCase):
    def setUp(self):
        zones = json.dumps({"auto": ["docs/**", "crates/app/**"], "new_files_only": ["changes/*.md"]})
        self.repo = make_repo({"tools/guard/zones.json": zones, "build.sh": "echo 1\n", "tools.sh": "echo t\n",
                               "docs/a.md": "a\n", "crates/app/x.rs": "fn x() {}\n"})
        git(self.repo, "checkout", "-q", "-b", "pr")
        self.approved = commit(self.repo, {"build.sh": "echo 2\n"})

    def on_main(self, files):
        git(self.repo, "checkout", "-q", "main")
        commit(self.repo, files)
        git(self.repo, "checkout", "-q", "pr")

    def merge_main(self):
        git(self.repo, "merge", "-q", "--no-edit", "main")
        return head_of(self.repo)

    def gate(self, head, approved=None):
        base = git(self.repo, "merge-base", "main", head)
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
            json.dump([rev("dtthaison", "APPROVED", approved or self.approved)], f)
        try:
            out = io.StringIO()
            with redirect_stdout(out):
                code = main(["gate", "--repo", str(self.repo), "--base", base, "--head", head, "--reviews", f.name])
        finally:
            os.unlink(f.name)
        return code, out.getvalue()

    def assert_carried(self, head):
        code, out = self.gate(head)
        self.assertEqual(code, 0, out)
        self.assertIn(f"Approved by the maintainer at {self.approved[:7]}, nothing protected since", out)

    def assert_needs_approval(self, head, approved=None):
        code, out = self.gate(head, approved)
        self.assertEqual(code, 1, out)
        self.assertIn("FAIL Needs the maintainer", out)

    def test_merge_from_main_keeps_the_approval(self):
        self.on_main({"tools.sh": "echo main\n", "docs/a.md": "main\n"})
        self.assert_carried(self.merge_main())

    def test_new_protected_file_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(commit(self.repo, {"tools.sh": "echo evil\n"}))

    def test_further_edit_of_the_approved_file_needs_a_new_one(self):
        self.assert_needs_approval(commit(self.repo, {"build.sh": "echo 3\n"}))

    def test_unprotected_edit_keeps_the_approval(self):
        self.assert_carried(commit(self.repo, {"docs/b.md": "b\n"}))

    def test_capability_in_the_zone_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(commit(self.repo, {"crates/app/x.rs": "fn x() { std::process::Command::new(\"sh\"); }\n"}))

    def test_protected_file_reverted_to_the_approved_content_keeps_it(self):
        commit(self.repo, {"build.sh": "echo 3\n"})
        self.assert_carried(commit(self.repo, {"build.sh": "echo 2\n"}))

    def test_main_changing_the_approved_file_needs_a_new_one(self):
        self.on_main({"build.sh": "echo main\n"})
        git(self.repo, "merge", "-q", "--no-edit", "-s", "ours", "main")
        self.assert_needs_approval(head_of(self.repo))

    def test_mode_change_after_approval_needs_a_new_one(self):
        git(self.repo, "update-index", "--chmod=+x", "build.sh")
        git(self.repo, "commit", "-q", "-m", "x")
        self.assert_needs_approval(head_of(self.repo))

    def test_baseline_growth_after_approval_needs_a_new_one(self):
        grown = json.dumps({"entries": ["NEW-RULE: x"]})
        self.assert_needs_approval(commit(self.repo, {BASELINE.as_posix(): grown}))

    def test_baseline_growth_in_the_zone_after_approval_needs_a_new_one(self):
        zones = json.dumps({"auto": ["docs/**", BASELINE.as_posix()], "new_files_only": []})
        git(self.repo, "checkout", "-q", "main")
        commit(self.repo, {"tools/guard/zones.json": zones})
        git(self.repo, "checkout", "-q", "pr")
        self.approved = self.merge_main()
        self.assert_needs_approval(commit(self.repo, {BASELINE.as_posix(): json.dumps({"entries": ["NEW: x"]})}))

    def test_approved_baseline_growth_carries_over_a_docs_edit(self):
        zones = json.dumps({"auto": ["docs/**", BASELINE.as_posix()], "new_files_only": []})
        git(self.repo, "checkout", "-q", "main")
        commit(self.repo, {"tools/guard/zones.json": zones})
        git(self.repo, "checkout", "-q", "pr")
        self.merge_main()
        self.approved = commit(self.repo, {BASELINE.as_posix(): json.dumps({"entries": ["NEW: x"]})})
        self.assert_carried(commit(self.repo, {"docs/b.md": "b\n"}))

    def index_entry(self, mode, text_or_sha, path):
        sha = text_or_sha
        if mode != "160000":
            sha = subprocess.run(["git", "-C", str(self.repo), "hash-object", "-w", "--stdin"],
                                 input=text_or_sha.encode(), check=True, capture_output=True,
                                 env=ENV).stdout.decode().strip()
        git(self.repo, "update-index", "--add", "--cacheinfo", f"{mode},{sha},{path}")
        git(self.repo, "commit", "-q", "-m", "entry")
        return head_of(self.repo)

    def test_protected_file_renamed_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(move(self.repo, "build.sh", "build2.sh"))

    def test_approved_file_deleted_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(commit(self.repo, {"build.sh": None}))

    def test_untouched_protected_file_deleted_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(commit(self.repo, {"tools.sh": None}))

    def test_approved_file_turned_into_a_symlink_needs_a_new_one(self):
        self.assert_needs_approval(self.index_entry("120000", "echo 2\n", "build.sh"))

    def test_new_gitlink_after_approval_needs_a_new_one(self):
        self.assert_needs_approval(self.index_entry("160000", self.approved, "vendor/lib"))

    def test_approved_gitlink_carries_until_it_moves(self):
        base_commit = git(self.repo, "rev-parse", "main")
        self.approved = self.index_entry("160000", base_commit, "vendor/lib")
        self.assert_carried(commit(self.repo, {"docs/b.md": "b\n"}))
        self.assert_needs_approval(self.index_entry("160000", self.approved, "vendor/lib"))

    def test_case_collision_at_the_head_needs_a_new_one(self):
        head = commit_exact(self.repo, {"docs/A.md": "a\n"})
        code, out = self.gate(head)
        self.assertEqual(code, 1, out)
        self.assertIn("CASE-COLLISION: docs/A.md vs docs/a.md", out)

    def test_new_file_main_added_meanwhile_is_free_until_the_pr_edits_it(self):
        self.on_main({"changes/main-note.md": "from main\n"})
        self.assert_carried(self.merge_main())
        self.assert_needs_approval(commit(self.repo, {"changes/main-note.md": "edited\n"}))

    def test_approved_commit_with_unrelated_history_falls_back(self):
        git(self.repo, "checkout", "-q", "--orphan", "stranger")
        stranger = commit(self.repo, {"build.sh": "echo 2\n"}, "stranger")
        git(self.repo, "checkout", "-q", "-f", "pr")
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assert_needs_approval(head, stranger)

    def test_a_guarded_path_missing_from_the_trees_falls_back(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assertFalse(carried(self.repo, "main", head, self.approved, {"build.sh", "no/such/path"}))
        self.assertTrue(carried(self.repo, "main", head, self.approved, {"build.sh"}))
        self.assertFalse(carried(self.repo, "main", head, self.approved, set()))

    def test_unknown_approved_commit_falls_back(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assert_needs_approval(head, "b" * 40)

    def test_malformed_approved_commit_falls_back(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assert_needs_approval(head, "--output=/tmp/x")

    def test_later_changes_requested_stops_the_carry(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        reviews = [rev("dtthaison", "APPROVED", self.approved, 1), rev("dtthaison", "CHANGES_REQUESTED", self.approved, 2)]
        self.assertEqual(approval_commits(reviews, MAINTAINERS), [])
        self.assertFalse(decide(R, reviews, head, lambda sha: True).passed)

    def test_decide_without_a_carry_check_keeps_todays_rule(self):
        self.assertFalse(decide(R, [rev("dtthaison", "APPROVED", "b" * 40)], H).passed)
        self.assertTrue(decide(R, [rev("dtthaison", "APPROVED", "b" * 40)], H, lambda sha: True).passed)


ALL = Zones(("**",), ())


class CarriedAcrossMainMergeTests(unittest.TestCase):
    LINES = [f"echo {i}\n" for i in range(1, 11)]

    def text(self, **edits):
        lines = list(self.LINES)
        for n, value in edits.items():
            lines[int(n[1:]) - 1] = value
        return "".join(lines)

    def setUp(self):
        zones = json.dumps({"auto": ["docs/**"], "new_files_only": ["changes/*.md"]})
        self.repo = make_repo({"tools/guard/zones.json": zones, "build.sh": self.text(), "other.sh": self.text(),
                               "docs/a.md": "a\n"})
        git(self.repo, "checkout", "-q", "-b", "pr")
        self.approved = commit(self.repo, {"build.sh": self.text(L2="echo two\n")})

    def on_main(self, files):
        git(self.repo, "checkout", "-q", "main")
        commit(self.repo, files)
        git(self.repo, "checkout", "-q", "pr")

    def merge_main(self):
        git(self.repo, "merge", "-q", "--no-edit", "main")
        return head_of(self.repo)

    def merge_with(self, edits):
        git(self.repo, "merge", "-q", "--no-edit", "--no-commit", "main")
        write(self.repo, edits)
        git(self.repo, "commit", "-q", "--no-edit")
        return head_of(self.repo)

    def carries(self, head, approved=None, default="main", base=None):
        base = base or git(self.repo, "merge-base", "main", head)
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
            json.dump([rev("dtthaison", "APPROVED", approved or self.approved)], f)
        try:
            out = io.StringIO()
            args = ["gate", "--repo", str(self.repo), "--base", base, "--head", head, "--reviews", f.name]
            with redirect_stdout(out):
                code = main(args + (["--default-ref", default] if default else []))
        finally:
            os.unlink(f.name)
        return code == 0 and "Approved by the maintainer at" in out.getvalue()

    def test_clean_merge_of_main_touching_the_approved_file_carries(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n"), "docs/a.md": "main\n"})
        head = self.merge_main()
        self.assertEqual(git(self.repo, "show", f"{head}:build.sh"), self.text(L2="echo two\n", L9="echo nine\n").strip())
        self.assertTrue(self.carries(head))

    def test_two_merges_of_main_and_an_unprotected_commit_between_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.merge_main()
        commit(self.repo, {"docs/b.md": "b\n"})
        self.on_main({"build.sh": self.text(L9="echo nine\n", L10="echo ten\n")})
        self.assertTrue(self.carries(self.merge_main()))

    def test_hand_resolved_conflict_in_the_protected_file_does_not_carry(self):
        self.on_main({"build.sh": self.text(L2="echo main\n")})
        merged = subprocess.run(["git", "-C", str(self.repo), "merge", "--no-edit", "main"], capture_output=True, env=ENV)
        self.assertNotEqual(merged.returncode, 0)
        write(self.repo, {"build.sh": self.text(L2="echo two\n")})
        git(self.repo, "commit", "-q", "--no-edit")
        self.assertFalse(self.carries(head_of(self.repo)))

    def test_merge_that_edits_the_protected_file_beyond_main_does_not_carry(self):
        self.on_main({"docs/a.md": "main\n"})
        head = self.merge_with({"build.sh": self.text(L2="echo two\n", L5="echo evil\n")})
        self.assertFalse(self.carries(head))

    def test_merge_that_edits_an_unprotected_file_beyond_main_does_not_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_with({"docs/c.md": "extra\n"})))

    def test_merge_that_drops_a_change_of_main_does_not_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        git(self.repo, "merge", "-q", "--no-edit", "-s", "ours", "main")
        self.assertFalse(self.carries(head_of(self.repo)))

    def test_protected_commit_after_a_clean_merge_does_not_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.merge_main()
        self.assertFalse(self.carries(commit(self.repo, {"build.sh": self.text(L2="echo two\n", L9="echo nine\n", L7="echo x\n")})))

    def test_protected_commit_before_a_clean_merge_does_not_carry(self):
        commit(self.repo, {"build.sh": self.text(L2="echo two\n", L7="echo x\n")})
        self.on_main({"docs/a.md": "main\n"})
        self.assertFalse(self.carries(self.merge_main()))

    def test_protected_commit_and_its_revert_before_a_merge_that_changes_main_do_not_carry(self):
        commit(self.repo, {"build.sh": self.text(L2="echo two\n", L7="echo x\n")})
        commit(self.repo, {"build.sh": self.text(L2="echo two\n")})
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_main()))

    def test_merge_of_a_branch_that_is_not_main_does_not_carry(self):
        git(self.repo, "checkout", "-q", "-b", "side", "main")
        commit(self.repo, {"docs/side.md": "s\n"})
        git(self.repo, "checkout", "-q", "pr")
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.merge_main()
        git(self.repo, "merge", "-q", "--no-edit", "side")
        self.assertFalse(self.carries(head_of(self.repo)))

    def test_octopus_merge_does_not_carry(self):
        git(self.repo, "checkout", "-q", "-b", "side", "main")
        commit(self.repo, {"docs/side.md": "s\n"})
        git(self.repo, "checkout", "-q", "pr")
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        git(self.repo, "merge", "-q", "--no-edit", "main", "side")
        self.assertFalse(self.carries(head_of(self.repo)))

    def test_merge_that_moves_the_approved_change_does_not_carry(self):
        self.on_main({"docs/a.md": "main\n"})
        moved = self.text(L5="echo two\n")
        self.assertFalse(self.carries(self.merge_with({"build.sh": moved})))

    def test_rewritten_approved_commit_falls_back(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        git(self.repo, "commit", "-q", "--amend", "--allow-empty", "-m", "amended")
        self.assertFalse(self.carries(self.merge_main()))

    def test_unknown_approved_commit_falls_back(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_main(), "c" * 40))

    def test_without_the_default_branch_tip_a_merge_is_not_carried(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_main(), default=None))

    def approve_both_files(self):
        git(self.repo, "reset", "-q", "--hard", "main")
        self.approved = commit(self.repo, {"build.sh": self.text(L2="echo two\n"), "other.sh": self.text(L2="echo two\n")})

    def test_restoring_another_approved_file_to_main_before_a_merge_does_not_carry(self):
        self.approve_both_files()
        commit(self.repo, {"other.sh": self.text()})
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_main()))

    def test_restoring_another_approved_file_to_main_after_a_merge_does_not_carry(self):
        self.approve_both_files()
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.merge_main()
        self.assertFalse(self.carries(commit(self.repo, {"other.sh": self.text()})))

    def test_reverting_a_file_to_dodge_a_conflict_does_not_carry(self):
        self.approve_both_files()
        self.on_main({"other.sh": self.text(L2="echo main\n"), "build.sh": self.text(L9="echo nine\n")})
        commit(self.repo, {"other.sh": self.text()})
        self.assertFalse(self.carries(self.merge_main()))

    def test_changing_and_reverting_a_file_the_approval_never_touched_does_not_carry(self):
        commit(self.repo, {"other.sh": self.text(L3="echo evil\n")})
        commit(self.repo, {"other.sh": self.text()})
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertFalse(self.carries(self.merge_main()))

    def test_main_editing_next_to_the_approved_change_does_not_carry(self):
        self.on_main({"build.sh": self.text(L4="echo main\n")})
        head = self.merge_main()
        self.assertEqual(git(self.repo, "show", f"{head}:build.sh"), self.text(L2="echo two\n", L4="echo main\n").strip())
        self.assertFalse(self.carries(head))

    def test_approved_change_that_a_merge_leaves_in_place_among_far_main_edits_carries(self):
        self.on_main({"build.sh": self.text(L8="echo main\n")})
        self.assertTrue(self.carries(self.merge_main()))

    def test_side_commit_already_in_main_is_not_the_default_branch_line(self):
        git(self.repo, "checkout", "-q", "-b", "old", "main")
        side = commit(self.repo, {"docs/old.md": "o\n"})
        git(self.repo, "checkout", "-q", "main")
        git(self.repo, "merge", "-q", "--no-ff", "--no-edit", "old")
        commit(self.repo, {"build.sh": self.text(L9="echo nine\n")})
        git(self.repo, "checkout", "-q", "pr")
        git(self.repo, "merge", "-q", "--no-edit", side)
        self.assertFalse(self.carries(self.merge_main()))

    def test_two_merge_bases_do_not_count_as_one(self):
        git(self.repo, "checkout", "-q", "-b", "left", "main")
        left = commit(self.repo, {"docs/l.md": "l\n"})
        git(self.repo, "checkout", "-q", "-b", "right", "main")
        right = commit(self.repo, {"docs/r.md": "r\n"})
        git(self.repo, "checkout", "-q", "-b", "m1", left)
        git(self.repo, "merge", "-q", "--no-edit", right)
        first = head_of(self.repo)
        git(self.repo, "checkout", "-q", "-b", "m2", right)
        git(self.repo, "merge", "-q", "--no-edit", left)
        second = head_of(self.repo)
        self.assertFalse(gate._single_merge_base(self.repo, first, second))
        self.assertTrue(gate._single_merge_base(self.repo, left, first))

    def test_mode_only_approval_carries_over_a_merge_that_edits_the_content(self):
        git(self.repo, "reset", "-q", "--hard", "main")
        os.chmod(self.repo / "build.sh", 0o755)
        git(self.repo, "add", "build.sh")
        git(self.repo, "commit", "-q", "-m", "mode")
        self.approved = head_of(self.repo)
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertTrue(self.carries(self.merge_main()))

    def test_approved_line_that_names_a_binary_diff_still_compares(self):
        git(self.repo, "reset", "-q", "--hard", "main")
        self.approved = commit(self.repo, {"build.sh": self.text(L2="Binary files a and b differ\n")})
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertTrue(self.carries(self.merge_main()))

    def test_restoring_an_approved_file_to_main_with_no_main_edit_on_the_kept_file_does_not_carry(self):
        self.approve_both_files()
        commit(self.repo, {"other.sh": self.text()})
        self.on_main({"docs/a.md": "main\n"})
        self.assertFalse(self.carries(self.merge_main()))

    def test_restoring_an_approved_file_to_main_without_any_merge_does_not_carry(self):
        self.approve_both_files()
        self.assertFalse(self.carries(commit(self.repo, {"other.sh": self.text()})))

    def test_unreadable_approved_diff_does_not_carry_even_on_the_plain_path(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assertTrue(self.carries(head))
        real = gate.checkin_groups
        calls = []

        def flaky(repo, base, head):
            calls.append(head)
            if len(calls) > 1:
                raise RuntimeError("boom")
            return real(repo, base, head)

        with mock.patch.object(gate, "checkin_groups", flaky):
            self.assertFalse(self.carries(head))

    def test_a_base_that_is_not_the_merge_base_with_the_default_branch_does_not_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        head = self.merge_main()
        older = git(self.repo, "rev-parse", "main~1")
        self.assertTrue(self.carries(head))
        self.assertFalse(self.carries(head, base=older))

    def test_criss_cross_history_with_the_default_branch_does_not_count(self):
        git(self.repo, "checkout", "-q", "-b", "left", "main")
        left = commit(self.repo, {"docs/l.md": "l\n"})
        git(self.repo, "checkout", "-q", "-b", "right", "main")
        right = commit(self.repo, {"docs/r.md": "r\n"})
        git(self.repo, "checkout", "-q", "-b", "m1", left)
        git(self.repo, "merge", "-q", "--no-edit", right)
        first = head_of(self.repo)
        git(self.repo, "checkout", "-q", "-b", "m2", right)
        git(self.repo, "merge", "-q", "--no-edit", left)
        second = head_of(self.repo)
        self.assertIsNone(gate.bases(self.repo, first, second, left, first))
        tip = git(self.repo, "rev-parse", "main")
        self.assertEqual(gate.bases(self.repo, tip, left, left, "main"), (tip, tip))

    def test_an_empty_diff_is_never_the_same_change(self):
        head = commit(self.repo, {"docs/b.md": "b\n"})
        self.assertIsNone(gate._own_changes(self.repo, self.approved, head, "build.sh"))
        self.assertIsNone(gate._own_changes(self.repo, self.approved, head, "BUILD.SH"))
        self.assertIsNotNone(gate._own_changes(self.repo, git(self.repo, "rev-parse", "main"), head, "build.sh"))

    def test_a_file_the_pr_created_in_a_new_files_zone_can_be_edited_and_removed_later(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        commit(self.repo, {"changes/mine.md": "one\n"})
        commit(self.repo, {"changes/mine.md": "two\n"})
        self.assertTrue(self.carries(self.merge_main()))
        self.assertTrue(self.carries(commit(self.repo, {"changes/mine.md": None})))

    def test_a_new_files_file_that_main_added_is_still_not_editable_after_the_approval(self):
        self.on_main({"changes/main.md": "from main\n", "build.sh": self.text(L9="echo nine\n")})
        self.merge_main()
        self.assertFalse(self.carries(commit(self.repo, {"changes/main.md": "edited\n"})))

    def test_a_pr_created_protected_file_edited_later_is_still_not_carried(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        commit(self.repo, {"extra.sh": "one\n"})
        self.assertFalse(self.carries(commit(self.repo, {"extra.sh": "two\n"})))

    def test_gate_reports_the_carry(self):
        self.on_main({"build.sh": self.text(L9="echo nine\n")})
        self.assertTrue(self.carries(self.merge_main()))


class GuardedPathsTests(unittest.TestCase):
    def guarded(self, change, zones=ALL):
        paths = guarded_paths([change], zones, [])
        self.assertTrue(needs_maintainer([change], zones))
        return paths

    def test_zone(self):
        self.assertIn("build.sh", self.guarded(Change("build.sh", "M"), Z))

    def test_case_shadow(self):
        zones = Zones(("docs/**", "!docs/decisions/**"), ())
        self.assertIn("docs/Decisions/0001.md", self.guarded(Change("docs/Decisions/0001.md", "A"), zones))

    def test_schema(self):
        change = Change(schema.STORE, "M", added=((1, "CREATE TABLE t (a)"),))
        self.assertIn(schema.STORE, self.guarded(change))

    def test_capability(self):
        change = Change("crates/app/x.rs", "M", added=((1, 'std::process::Command::new("sh");'),))
        self.assertIn("crates/app/x.rs", self.guarded(change))

    def test_weakening(self):
        change = Change("docs/a.md", "M", added=((1, "a\u200bb"),))
        self.assertIn("docs/a.md", self.guarded(change))

    def test_rename_guards_both_ends(self):
        self.assertEqual(guarded_paths([Change("b.sh", "R", "build.sh")], Z, []), {"b.sh", "build.sh"})

    def test_clean_change_guards_nothing(self):
        self.assertEqual(guarded_paths([Change("docs/a.md", "M", added=((1, "fine"),))], ALL, []), set())

    def test_a_reason_no_single_change_explains_stops_the_carry(self):
        def cross(changes, zones):
            return ["X-CROSS: a vs b"] if len(changes) > 1 else []
        with mock.patch("guard.gate.needs_maintainer", cross):
            self.assertIsNone(flagged_paths([Change("a", "M"), Change("b", "M")], ALL))
            self.assertIsNone(guarded_paths([Change("a", "M"), Change("b", "M")], ALL, []))

    def groups(self, base_files, head_files):
        repo = make_repo(base_files)
        base = head_of(repo)
        head = commit(repo, head_files)
        return checkin_groups(repo, base, head)

    def assert_guarded_by_checkin(self, groups, path):
        self.assertTrue(any(found for found, _ in groups))
        self.assertIn(path, guarded_paths([], ALL, groups))

    def test_baseline(self):
        path = BASELINE.as_posix()
        groups = self.groups({path: json.dumps({"entries": []})}, {path: json.dumps({"entries": ["X: y"]})})
        self.assert_guarded_by_checkin(groups, path)

    def test_provider_gaps(self):
        for path in PROVIDER_FILES:
            groups = self.groups({path: json.dumps({"entries": []})}, {path: json.dumps({"entries": ["codex x"]})})
            self.assert_guarded_by_checkin(groups, path)

    def test_agent_paths(self):
        path = agentpaths.GOLDEN.as_posix()
        empty = {"commands": [], "planned": [], "userOnly": [], "internal": []}
        grown = dict(empty, planned=[{"op": "a.two", "feature": "f", "phase": 2}])
        groups = self.groups({path: json.dumps(empty)}, {path: json.dumps(grown)})
        self.assert_guarded_by_checkin(groups, path)

    def test_preview(self):
        gaps = preview.GAPS.as_posix()
        groups = self.groups({gaps: json.dumps({"entries": ["notchling turn.send"]})}, {"changes/agent.md": (
            "---\nkind: feature\n---\nNotchling Agent is now a provider like Claude Code.\n")})
        self.assert_guarded_by_checkin(groups, "changes/agent.md")
        self.assertIn(gaps, guarded_paths([], ALL, groups))

    def test_checkin_reasons_are_the_groups(self):
        path = BASELINE.as_posix()
        repo = make_repo({path: json.dumps({"entries": []})})
        base = head_of(repo)
        head = commit(repo, {path: json.dumps({"entries": ["X: y"]})})
        self.assertEqual(gate.checkin_reasons(repo, base, head),
                         [r for found, _ in checkin_groups(repo, base, head) for r in found])


if __name__ == "__main__":
    unittest.main()
