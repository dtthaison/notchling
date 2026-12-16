import io
import json
import os
import unittest
from contextlib import redirect_stdout

from guard import rules
from guard.__main__ import main
from guard.lint import GUARD_RULES, RULES, rule
from tests.helpers import commit, make_repo

FIXTURE_REPO = make_repo({"README.md": "x\n"})
BASELINE = "tools/guard/lint-baseline.json"
FEATURE = "crates/app/src/chat/x.rs"
TWO_BRANCHES = ("fn f(t: Tool) -> u8 {\n    match t {\n        Tool::Codex => 1,\n        Tool::Claude | Tool::Antigravity => 2,\n"
                "        _ => 0,\n    }\n}\n")
THREE_BRANCHES = TWO_BRANCHES + "fn g(t: Tool) -> bool { t == Tool::Notchling }\n"
ONE_BRANCH = "fn f(t: Tool) -> u8 {\n    match t {\n        Tool::Codex => 1,\n        _ => 0,\n    }\n}\n"


def in_repo(repo, argv):
    cwd = os.getcwd()
    out = io.StringIO()
    try:
        os.chdir(repo)
        with redirect_stdout(out):
            code = main(argv)
    finally:
        os.chdir(cwd)
    return code, out.getvalue()


def hits(rule_id, path, text):
    return rule(rule_id).check(path, text.splitlines(), FIXTURE_REPO)


class GuardRuleTests(unittest.TestCase):
    def test_every_rule_fails_on_its_bad_example(self):
        for r in GUARD_RULES:
            self.assertTrue(r.check(r.bad[0], r.bad[1].splitlines(), FIXTURE_REPO), r.id)
            self.assertTrue(r.applies(r.bad[0]), r.id)

    def test_every_rule_passes_its_good_example(self):
        for r in GUARD_RULES:
            self.assertEqual(r.check(r.good[0], r.good[1].splitlines(), FIXTURE_REPO), [], r.id)

    def test_ids_are_guard_ids_and_apart_from_lint(self):
        self.assertEqual([r.id for r in GUARD_RULES], ["GUARD-TOOL-BRANCH", "GUARD-FORGE", "GUARD-FEATURE-COVERAGE"])
        self.assertFalse({r.id for r in GUARD_RULES} & {r.id for r in RULES})

    def test_each_rule_has_a_probe_that_fires(self):
        for r in GUARD_RULES:
            self.assertTrue(rules.REGISTRY[r.id](), r.id)


class ToolBranchTests(unittest.TestCase):
    def test_counts_one_per_branching_line(self):
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, THREE_BRANCHES)), 3)

    def test_every_tool_enum_counts(self):
        for line in ("Source::Antigravity => x,", "Self::Claude => x,", "Kind::ClaudeCode(id) => x,",
                     "if matches!(t, Agent::Notchling) {}", "if let Tool::Codex = t {}",
                     "    | Tool::Codex"):
            self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, line)), 1, line)

    def test_string_compares_count(self):
        for line in ('if name == "claude" {}', 'match s { "codex" => 1, _ => 0 }', 'if row.starts_with("agy:") {}',
                     'if "antigravity" != name {}', 'Some("codex") | Some("agy") => x,'):
            self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, line)), 1, line)

    def test_naming_a_tool_is_not_a_branch(self):
        text = ('fn f() { start(Tool::Codex); let t = Tool::Claude; let v = vec![Tool::Codex, Tool::Agy]; }\n'
                'fn g() { run("codex"); let a = x || Tool::PROVIDERS.is_empty(); }\n'
                'fn h() { let s = "Tool::Codex => 1"; }\n'
                'fn k() { tools::claude::read(); }\n')
        self.assertEqual(hits("GUARD-TOOL-BRANCH", FEATURE, text), [])

    def test_inline_test_module_is_skipped(self):
        text = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { assert!(t == Tool::Codex); }\n}\n"
        self.assertEqual(hits("GUARD-TOOL-BRANCH", FEATURE, text), [])

    def test_tools_own_places_are_allowed(self):
        r = rule("GUARD-TOOL-BRANCH")
        for path in ("crates/engine/src/contract/tool.rs", "crates/engine/src/tools/codex/children.rs",
                     "crates/app/src/claude/limits.rs", "crates/agent/src/run.rs", "crates/app/src/agy/x.rs",
                     "crates/notchlingd/src/codex_cli.rs", "crates/engine/src/antigravity.rs",
                     "crates/app/src/chat/x_tests.rs", "crates/engine/tests/a.rs"):
            self.assertFalse(r.applies(path), path)
        for path in (FEATURE, "crates/notchlingd/src/delegate_cli.rs", "crates/engine/src/accounts/mod.rs"):
            self.assertTrue(r.applies(path), path)


class ForgeTests(unittest.TestCase):
    def test_direct_github_calls_count(self):
        for line in ('let out = Command::new("gh").arg("api").output();', 'const GH: &str = "/opt/homebrew/bin/gh";',
                     'let url = "https://api.github.com/repos";', 'format!("https://github.com/{owner}/{repo}/pull/{n}")',
                     'let raw = "https://raw.githubusercontent.com/a/b/main/x";', "let c = octocrab::instance();",
                     'if remote.starts_with("git@github.com:") {}'):
            self.assertEqual(len(hits("GUARD-FORGE", "crates/engine/src/x.rs", line)), 1, line)

    def test_other_words_do_not_count(self):
        text = ('fn f() { let high = "high"; let v = vector(); let s = "gh pr"; let g = "github"; }\n'
                'fn g() { let x = "not gh"; }\n')
        self.assertEqual(hits("GUARD-FORGE", "crates/engine/src/x.rs", text), [])

    def test_adapter_and_tests_are_allowed(self):
        r = rule("GUARD-FORGE")
        for path in ("crates/engine/src/forge/github/client.rs", "crates/engine/src/forge/github.rs",
                     "crates/notchlingd/src/x_tests.rs", "crates/notchlingd/tests/forge.rs"):
            self.assertFalse(r.applies(path), path)
        self.assertTrue(r.applies("crates/engine/src/bots/merge.rs"))


class CoverageTests(unittest.TestCase):
    PATH = "crates/engine/src/contract/notchling/support.rs"
    GOOD = rule("GUARD-FEATURE-COVERAGE").good[1]

    def test_missing_deny_fails(self):
        self.assertEqual(hits("GUARD-FEATURE-COVERAGE", self.PATH, self.GOOD.replace("#![deny", "// #![deny")),
                         [(0, "no #![deny(clippy::wildcard_enum_match_arm)]")])

    def test_loosening_fails(self):
        for attr in ("#[allow(clippy::wildcard_enum_match_arm)]", "#[expect(clippy::wildcard_enum_match_arm)]",
                     "#[allow(clippy::restriction)]", "#[cfg_attr(test, warn(clippy::wildcard_enum_match_arm))]"):
            text = self.GOOD.replace("pub fn support", attr + "\npub fn support")
            self.assertEqual(len(hits("GUARD-FEATURE-COVERAGE", self.PATH, text)), 1, attr)

    def test_applies_to_each_tools_support_only(self):
        r = rule("GUARD-FEATURE-COVERAGE")
        for tool in ("claude", "codex", "antigravity", "notchling"):
            self.assertTrue(r.applies(f"crates/engine/src/contract/{tool}/support.rs"), tool)
        self.assertFalse(r.applies("crates/engine/src/contract/support.rs"))
        self.assertFalse(r.applies("crates/engine/src/contract/codex/subagents.rs"))

    def test_repository_support_files_pass(self):
        root = rules.PACKAGE_ROOT.parents[1]
        for tool in ("claude", "codex", "antigravity", "notchling"):
            path = f"crates/engine/src/contract/{tool}/support.rs"
            lines = (root / path).read_text(encoding="utf-8").splitlines()
            self.assertEqual(rule("GUARD-FEATURE-COVERAGE").check(path, lines, root), [], tool)


class PerFileBaselineTests(unittest.TestCase):
    def test_baseline_passes_and_a_new_branch_fails(self):
        repo = make_repo({FEATURE: TWO_BRANCHES})
        self.assertEqual(in_repo(repo, ["lint", "--write-baseline"])[0], 0)
        entries = json.loads((repo / BASELINE).read_text())["entries"]
        self.assertEqual(entries, [f"GUARD-TOOL-BRANCH|{FEATURE}|branch on a tool name"] * 2)
        self.assertEqual(in_repo(repo, ["lint"])[0], 0)
        commit(repo, {FEATURE: THREE_BRANCHES})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn(f"{FEATURE}:8: GUARD-TOOL-BRANCH", out)

    def test_moving_a_branch_within_the_file_passes(self):
        repo = make_repo({FEATURE: TWO_BRANCHES})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: "fn z() {}\n" + TWO_BRANCHES.replace("Tool::Codex", "Tool::Notchling")})
        self.assertEqual(in_repo(repo, ["lint"])[0], 0)

    def test_a_branch_in_another_file_fails(self):
        repo = make_repo({FEATURE: TWO_BRANCHES})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: ONE_BRANCH, "crates/app/src/notch/y.rs": ONE_BRANCH})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn("crates/app/src/notch/y.rs:3: GUARD-TOOL-BRANCH", out)

    def test_a_removed_branch_shrinks_the_baseline(self):
        repo = make_repo({FEATURE: TWO_BRANCHES, "crates/engine/src/x.rs": 'fn f() { Command::new("gh"); }\n'})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: ONE_BRANCH, "crates/engine/src/x.rs": "fn f(forge: &dyn Forge) {}\n"})
        self.assertEqual(in_repo(repo, ["lint", "--update-baseline"])[0], 0)
        entries = json.loads((repo / BASELINE).read_text())["entries"]
        self.assertEqual(entries, [f"GUARD-TOOL-BRANCH|{FEATURE}|branch on a tool name"])

    def test_a_new_forge_call_cannot_enter_the_baseline(self):
        repo = make_repo({BASELINE: json.dumps({"entries": []}),
                          "crates/engine/src/x.rs": 'fn f() { Command::new("gh"); }\n'})
        code, out = in_repo(repo, ["lint", "--update-baseline"])
        self.assertEqual(code, 1)
        self.assertIn("GUARD-FORGE", out)


if __name__ == "__main__":
    unittest.main()
