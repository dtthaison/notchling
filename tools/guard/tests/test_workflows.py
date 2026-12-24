import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WORKFLOWS = ROOT / ".github/workflows"


def read(path):
    return "".join(l for l in (ROOT / path).read_text().splitlines(keepends=True) if not l.lstrip().startswith("#"))


FETCH = 'origin "pull/'


def jobs(text):
    block = text.split("\njobs:\n", 1)[1]
    return re.findall(r"^  ([A-Za-z0-9_-]+):", block, re.M)


GATE = ".github/workflows/maintainer-gate.yml"
PR_SIGNAL = ".github/workflows/pr-signal.yml"
DEFAULT_BRANCH_REF = "${{ github.event.repository.default_branch }}"


SHA = "0123456789abcdef0123456789abcdef01234567"


def pr(number, state="open", base="main", sha=SHA, repo="fork/r", ref="topic"):
    return {"number": number, "state": state, "base": {"ref": base},
            "head": {"sha": sha, "ref": ref, "repo": {"full_name": repo}}}


def job_texts(text):
    block = text.split("\njobs:\n", 1)[1]
    parts = re.split(r"(?m)^  ([A-Za-z0-9_-]+):\s*$", block)
    return dict(zip(parts[1::2], parts[2::2]))


def step_named(text, prefix):
    for step in re.split(r"(?m)^(?=      - )", text):
        if re.match(r"      - name: " + re.escape(prefix), step):
            return step
    raise AssertionError("no step named " + prefix)


def run_script(step):
    m = re.search(r"run: \|\n((?:[ ]{10,}.*\n?|\n)+)", step)
    assert m, step
    return textwrap.dedent(m.group(1))


class WorkflowTests(unittest.TestCase):
    def test_gate_workflow_checks_out_base_only(self):
        text = read(GATE)
        self.assertNotIn("pull_request_target", text)
        self.assertIn("workflow_run", text)
        self.assertNotIn("github.event.pull_request.head", text)
        refs = re.findall(r"(?m)^\s*(?:-\s*)?ref:\s*(.*?)\s*$", text)
        self.assertEqual(refs, [DEFAULT_BRANCH_REF])
        self.assertEqual(text.count("actions/checkout@"), 1)
        self.assertIn("persist-credentials: false", text)
        self.assertNotIn("actions/checkout@", text.split(FETCH)[1])

    def test_gate_reports_the_shadow_tier_from_rules_on_the_default_branch(self):
        text = read(GATE)
        step = step_named(text, "Decide and post")
        self.assertIn('--rules-ref "origin/$DEFAULT_BRANCH"', step)
        self.assertIn("python3 -m guard gate", step)
        self.assertEqual(text.count("actions/checkout@"), 1)
        self.assertEqual(re.findall(r"(?m)^\s*(?:-\s*)?ref:\s*(.*?)\s*$", text), [DEFAULT_BRANCH_REF])
        self.assertNotIn("ref: ${{ github.event.pull_request.head", text)
        self.assertNotIn("github.event.pull_request.head", text)

    def test_no_workflow_uses_pull_request_target(self):
        for f in sorted(WORKFLOWS.glob("*.yml")):
            self.assertNotIn("pull_request_target", read(f".github/workflows/{f.name}"), f.name)

    def test_gate_starts_after_both_signals(self):
        text = read(GATE)
        on = text.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertEqual(re.findall(r"(?m)^  ([a-z_]+):", on), ["workflow_run"])
        names = re.search(r"workflows: \[(.*?)\]", on).group(1)
        self.assertEqual({n.strip().strip('"') for n in names.split(",")}, {"Review signal", "Pull request signal"})
        self.assertRegex(on, r"types: \[completed\]")
        self.assertNotRegex(on, r"(?m)^\s+branches:")
        self.assertIn("name: Pull request signal", read(PR_SIGNAL))
        self.assertIn("name: Review signal", read(".github/workflows/review-signal.yml"))

    def test_gate_judges_only_prs_into_main_and_reruns_on_retarget(self):
        text = read(PR_SIGNAL)
        block = text.split("\n  pull_request:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertRegex(block, r"(?m)^\s+branches: \[main\]\s*$")
        types = re.search(r"types: \[(.*?)\]", block).group(1).replace(" ", "").split(",")
        self.assertIn("edited", types)
        self.assertLessEqual({"opened", "synchronize", "reopened", "ready_for_review"}, set(types))

    def test_pr_signal_has_no_permissions_and_runs_nothing(self):
        text = read(PR_SIGNAL)
        self.assertRegex(text, r"(?m)^permissions:\s*\{\}\s*$")
        self.assertRegex(text, r"(?m)^  pull_request:\s*$")
        self.assertNotIn("uses:", text)
        self.assertNotIn("secrets.", text)
        self.assertNotIn("github.token", text)
        self.assertNotIn("GITHUB_TOKEN", text)
        self.assertNotIn("if:", text)
        for run in re.findall(r"run: (.*)", text):
            self.assertNotIn("${{", run)
        for run in re.findall(r"run: [|>][-+]?\n((?:[ ]{10,}.*\n?|\n)+)", text):
            self.assertNotIn("${{", run)

    def test_gate_concurrency_never_cancels_another_run(self):
        text = read(GATE)
        group = re.search(r"(?m)^  group: (.*)$", text).group(1)
        self.assertEqual(group, "maintainer-gate-${{ github.event.workflow_run.id }}")
        self.assertRegex(text, r"(?m)^  cancel-in-progress: false\s*$")
        self.assertNotIn("github.event.pull_request", text)

    def test_gate_merge_base_is_against_the_default_branch(self):
        text = read(GATE)
        self.assertIn("DEFAULT_BRANCH: " + DEFAULT_BRANCH_REF, text)
        self.assertNotIn("BASE_REF", text)
        mb = [l for l in text.splitlines() if "merge-base" in l]
        self.assertEqual(len(mb), 1, mb)
        self.assertIn('"origin/$DEFAULT_BRANCH"', mb[0])
        self.assertNotIn("base_ref", mb[0])
        fetch = [l for l in text.splitlines() if "fetch --no-tags" in l]
        self.assertEqual(len(fetch), 2, fetch)
        self.assertIn("refs/heads/$DEFAULT_BRANCH:refs/remotes/origin/$DEFAULT_BRANCH", fetch[0])
        self.assertTrue(fetch[1].rstrip(" \\").endswith('fetch --no-tags origin "$sha" </dev/null'), fetch[1])

    def test_gate_fetches_only_hex_approved_commits(self):
        step = step_named(read(GATE), "Fetch the maintainer's approved commits")
        self.assertIn("approval_commits", step)
        self.assertIn('case "$sha" in *[!0-9a-f]*|"") continue;; esac', step)
        self.assertNotIn("checkout", step)

    def test_gate_steps_after_lookup_run_only_when_it_says_post(self):
        text = read(GATE)
        for name in ("Fetch the PR head", "Fetch the maintainer's approved commits", "Decide and post"):
            self.assertRegex(step_named(text, name), r"(?m)^        if: steps\.pr\.outputs\.post == 'true'\s*$", name)

    def lookup(self, listed, base_env=None):
        script = run_script(step_named(read(GATE), "Find the pull request"))
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, True)
        gh = tmp / "bin" / "gh"
        gh.parent.mkdir()
        (tmp / "list.json").write_text(json.dumps(listed))
        gh.write_text('#!/bin/sh\ncase "$*" in\n'
                      '  *"commits/' + SHA + '/pulls?per_page=100"*) cat "$FAKE_LIST" ;;\n'
                      '  *.head.sha*) echo ' + SHA + ' ;;\n'
                      '  *) echo "unexpected gh call: $*" >&2; exit 98 ;;\nesac\n')
        gh.chmod(gh.stat().st_mode | stat.S_IXUSR)
        (tmp / "find.sh").write_text(script)
        out = tmp / "out"
        out.write_text("")
        env = dict(os.environ, PATH=str(gh.parent) + os.pathsep + os.environ["PATH"], GH_REPO="o/r",
                   RUN_HEAD=SHA, DEFAULT_BRANCH="main", FAKE_LIST=str(tmp / "list.json"),
                   RUN_PATH=".github/workflows/pr-signal.yml", RUN_HEAD_REPO="fork/r", RUN_HEAD_BRANCH="topic",
                   GITHUB_OUTPUT=str(out))
        env.update(base_env or {})
        r = subprocess.run(["bash", str(tmp / "find.sh")], env=env, capture_output=True, text=True,
                           timeout=60, stdin=subprocess.DEVNULL)
        return r, out.read_text().splitlines()

    def test_gate_lookup_picks_the_open_pull_request_into_the_default_branch(self):
        closed = pr(3, state="closed")
        other_base = pr(4, base="feature-b")
        open_main = pr(7)
        other_sha = pr(5, sha="f" * 40)
        other_repo = pr(6, repo="elsewhere/r")
        other_branch = pr(8, ref="other")
        cases = [
            ("single", [open_main], "7"),
            ("closed first", [closed, open_main], "7"),
            ("non-main first", [other_base, open_main], "7"),
            ("closed and non-main first", [closed, other_base, open_main], "7"),
            ("other sha, repo and branch first", [other_sha, other_repo, other_branch, open_main], "7"),
            ("only closed", [closed], None),
            ("only non-main", [other_base], None),
            ("none", [], None),
            ("not a list", None, None),
        ]
        for name, listed, number in cases:
            with self.subTest(name=name):
                r, got = self.lookup(listed)
                self.assertEqual(r.returncode, 0, r.stderr)
                if number:
                    self.assertEqual(got, ["post=true", "number=" + number, "head=" + SHA])
                else:
                    self.assertEqual(got, [])

    def test_gate_lookup_for_a_review_signal_does_not_need_the_repository_and_branch(self):
        review = {"RUN_PATH": ".github/workflows/review-signal.yml", "RUN_HEAD_REPO": "", "RUN_HEAD_BRANCH": ""}
        r, got = self.lookup([pr(3, state="closed"), pr(4, base="feature-b"), pr(7)], review)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(got, ["post=true", "number=7", "head=" + SHA])
        r, got = self.lookup([pr(7, repo="elsewhere/r", ref="other")], review)
        self.assertEqual(got, ["post=true", "number=7", "head=" + SHA])

    def test_gate_lookup_is_case_blind_on_the_repository_and_fails_on_several_matches(self):
        r, got = self.lookup([pr(7, repo="Fork/R")])
        self.assertEqual(got, ["post=true", "number=7", "head=" + SHA])
        r, got = self.lookup([pr(7), pr(9)])
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(got, [])
        r, got = self.lookup([pr(7), pr(9, repo="elsewhere/r")])
        self.assertEqual(got, ["post=true", "number=7", "head=" + SHA])

    def test_only_the_release_workflow_can_write_contents(self):
        writers = [f.name for f in sorted(WORKFLOWS.glob("*.yml")) if re.search(r"contents:\s*write", read(f".github/workflows/{f.name}"))]
        self.assertEqual(writers, ["release.yml"])

    def test_phone_checks_run_on_every_pull_request(self):
        text = read(".github/workflows/phone.yml")
        self.assertNotRegex(text, r"(?m)^\s*paths(-ignore)?:")
        self.assertRegex(text, r"(?m)^  pull_request:\s*$")

    def test_gate_workflow_never_runs_pr_code(self):
        text = read(".github/workflows/maintainer-gate.yml")
        after_fetch = text.split(FETCH)[1]
        self.assertNotRegex(after_fetch, r"git (checkout|switch|worktree)")
        self.assertIn("--post", text)
        self.assertRegex(text, r"statuses:\s*write")

    def test_gate_untrusted_values_go_through_env(self):
        text = read(".github/workflows/maintainer-gate.yml")
        for run in re.findall(r"run: \|\n((?:\s{10,}.*\n?)+)", text):
            self.assertNotIn("${{", run)

    def test_review_signal_has_no_permissions(self):
        text = read(".github/workflows/review-signal.yml")
        self.assertRegex(text, r"permissions:\s*\{\}")
        self.assertIn("name: Review signal", text)
        self.assertNotIn("actions/checkout", text)

    def test_code_jobs_have_no_secrets(self):
        for f in ("guard.yml", "phone.yml", "rust.yml"):
            self.assertNotIn("secrets.", read(".github/workflows/" + f), f)

    def test_every_workflow_sets_permissions(self):
        for f in sorted(WORKFLOWS.glob("*.yml")):
            self.assertRegex(f.read_text(), r"(?m)^permissions:", f.name)

    def test_required_check_jobs_exist(self):
        found = {j for f in WORKFLOWS.glob("*.yml") for j in jobs(f.read_text())}
        for name in ("guard", "phone-analyze", "phone-test", "rust-test", "rust-clippy", "rust-deny"):
            self.assertIn(name, found)

    def test_required_check_workflows_run_in_a_merge_group(self):
        for f in ("guard.yml", "phone.yml", "rust.yml"):
            on = read(".github/workflows/" + f).split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
            self.assertRegex(on, r"(?m)^  merge_group:\s*$", f)
            self.assertRegex(on, r"(?m)^  pull_request:\s*$", f)

    def test_a_newer_push_cancels_the_checks_of_the_older_one(self):
        for f in ("guard.yml", "phone.yml", "rust.yml"):
            text = read(".github/workflows/" + f)
            block = text.split("\nconcurrency:\n", 1)[1].split("\n\n", 1)[0]
            self.assertRegex(block, r"(?m)^  group: [a-z]+-\$\{\{ github\.ref \}\}$", f)
            self.assertRegex(block, r"(?m)^  cancel-in-progress: true$", f)

    def test_no_job_of_a_push_to_main_asks_github_for_a_mac(self):
        for f in ("guard.yml", "phone.yml", "rust.yml"):
            for name, job in job_texts(read(".github/workflows/" + f)).items():
                if not re.search(r"(?m)^    runs-on: .*macos", job):
                    continue
                runs_on = re.search(r"(?m)^    runs-on: (.*)$", job).group(1)
                condition = re.search(r"(?m)^    if: (.*)$", job)
                own_mac = "github.event_name == 'push' ||" in runs_on and "m1-macos" in runs_on
                never_on_push = condition and "github.event_name == 'pull_request'" in condition.group(1)
                self.assertTrue(own_mac or never_on_push, f"{f}: {name}")

    def test_rust_cache_saves_only_from_main(self):
        for f in sorted(WORKFLOWS.glob("*.yml")):
            for step in re.split(r"(?m)^(?=\s+- )", read(f".github/workflows/{f.name}")):
                if "Swatinem/rust-cache@" in step:
                    self.assertIn("save-if: ${{ github.ref == 'refs/heads/main' }}", step, f.name)

    def test_rust_test_needs_every_system_outside_a_pull_request(self):
        text = read(".github/workflows/rust.yml")
        job = text.split("\n  rust-test:\n", 1)[1].split("\n  rust-clippy:\n", 1)[0]
        self.assertIn("if: always()", job)
        self.assertIn('if [ "$EVENT" != "pull_request" ]; then test "$SYSTEMS" = \'["macos-latest","ubuntu-latest","windows-latest"]\'; fi', job)
        self.assertIn('case "$SYSTEMS" in *\'"ubuntu-latest"\'*) ;; *) exit 1;; esac', job)

    def test_rust_clippy_job_checks_formatting_before_clippy(self):
        text = read(".github/workflows/rust.yml")
        job = text.split("\n  rust-clippy:\n", 1)[1].split("\n  rust-deny:\n", 1)[0]
        self.assertIn("cargo fmt --all --check", job)
        self.assertIn("cargo clippy", job)
        self.assertLess(job.index("cargo fmt --all --check"), job.index("cargo clippy"))

    def test_guard_job_runs_every_check(self):
        text = read(".github/workflows/guard.yml")
        for cmd in ("unittest discover -s tools/guard/tests", "unittest discover -s tools/agents/tests",
                    "unittest discover -s tools/release/tests", "guard lint", "guard pins", "guard codeowners --check", "guard rulesets"):
            self.assertIn(cmd, text)

    def test_pr_workflows_dont_persist_credentials(self):
        for f in ("guard.yml", "phone.yml", "rust.yml", "maintainer-gate.yml"):
            text = read(".github/workflows/" + f)
            self.assertEqual(text.count("actions/checkout@"), text.count("persist-credentials: false"), f)


if __name__ == "__main__":
    unittest.main()
