import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

import quarantine_filter

ROOT = Path(__file__).resolve().parents[3]


def entry(test, check="rust-test", os_name=None, expires="2099-01-01", **more):
    row = {"test": test, "check": check, "issue": 4, "added": "2026-12-01", "expires": expires,
           "evidence": ["https://x.test/1", "https://x.test/2"]}
    if os_name:
        row["os"] = os_name
    row.update(more)
    return row


def run(rows, *args, today="2026-12-09", raw=None):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "q.json"
        if raw is not None:
            path.write_text(raw)
        elif rows is not None:
            path.write_text(json.dumps(rows))
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = quarantine_filter.main(["--file", str(path), "--today", today, *args])
    return code, out.getvalue(), err.getvalue()


class NamesTest(unittest.TestCase):
    def test_lists_the_live_tests_of_one_check_sorted(self):
        rows = [entry("zed"), entry("alpha"), entry("other", check="lint")]
        code, out, _ = run(rows, "names", "--check", "rust-test")
        self.assertEqual((code, out), (0, "alpha\nzed\n"))

    def test_an_expired_entry_is_not_listed(self):
        rows = [entry("old", expires="2026-12-09"), entry("new", expires="2026-12-10")]
        _, out, _ = run(rows, "names", "--check", "rust-test")
        self.assertEqual(out, "new\n")

    def test_an_entry_for_one_os_covers_only_that_os(self):
        rows = [entry("a", os_name="linux"), entry("b")]
        self.assertEqual(run(rows, "names", "--check", "rust-test", "--os", "linux")[1], "a\nb\n")
        self.assertEqual(run(rows, "names", "--check", "rust-test", "--os", "macos")[1], "b\n")
        self.assertEqual(run(rows, "names", "--check", "rust-test")[1], "b\n")

    def test_a_missing_or_empty_file_lists_nothing(self):
        self.assertEqual(run(None, "names", "--check", "rust-test"), (0, "", ""))
        self.assertEqual(run(None, "names", "--check", "rust-test", raw="  \n")[:2], (0, ""))


class NextestTest(unittest.TestCase):
    def test_no_quarantine_runs_everything(self):
        self.assertEqual(run([], "nextest", "--check", "rust-test")[1], "all()\n")

    def test_the_filter_leaves_out_each_live_test(self):
        code, out, _ = run([entry("a::b"), entry("c")], "nextest", "--check", "rust-test")
        self.assertEqual((code, out), (0, "not (test(=a::b) | test(=c))\n"))

    def test_a_name_that_is_not_plain_never_reaches_the_filter(self):
        code, out, err = run([entry("a) | all("), entry("ok")], "nextest", "--check", "rust-test")
        self.assertEqual((code, out), (0, "not (test(=ok))\n"))
        self.assertIn("skipped", err)


class BrokenFileTest(unittest.TestCase):
    def test_a_file_that_does_not_parse_fails_and_says_why(self):
        for raw in ("{", json.dumps([{"test": "a", "reason": "slow"}]), json.dumps({"a": 1})):
            code, out, err = run(None, "names", "--check", "rust-test", raw=raw)
            self.assertEqual((code, out), (1, ""), raw)
            self.assertIn("q.json", err)


class RepoFileTest(unittest.TestCase):
    def test_the_file_in_this_repository_reads(self):
        path = ROOT / ".notchling" / "quarantine.json"
        if path.exists():
            code, _, err = run(None, "names", "--check", "rust-test", raw=path.read_text())
            self.assertEqual((code, err), (0, ""))


if __name__ == "__main__":
    unittest.main()
