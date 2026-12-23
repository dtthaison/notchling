import io
import json
import os
import unittest
from contextlib import redirect_stdout
from pathlib import Path

from guard import lint, rules
from guard.__main__ import main
from guard.lint import FORGE_TEXT, GUARD_RULES, NO_SUPPORT, RULES, TOOL_BRANCH_TEXT, rule
from tests.helpers import commit, make_repo

FIXTURE_REPO = make_repo({"README.md": "x\n"})
BASELINE = "tools/guard/lint-baseline.json"
FEATURE = "crates/app/src/chat/x.rs"
TWO_ARMS = ("fn f(t: Tool) -> u8 {\n    match t {\n        Tool::Codex => 1,\n        Tool::Claude | Tool::Antigravity => 2,\n"
            "        _ => 0,\n    }\n}\n")
WITH_COMPARE = TWO_ARMS + "fn g(t: Tool) -> bool { t == Tool::Notchling }\n"
ONE_ARM = "fn f(t: Tool) -> u8 {\n    match t {\n        Tool::Codex => 1,\n        _ => 0,\n    }\n}\n"
TOOL_ENTRY = f"GUARD-TOOL-BRANCH|{FEATURE}|{TOOL_BRANCH_TEXT}"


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


def hits(rule_id, path, text, repo=FIXTURE_REPO):
    return rule(rule_id).check(path, text.splitlines(), repo)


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

    def test_test_files_are_skipped(self):
        for rule_id in ("GUARD-TOOL-BRANCH", "GUARD-FORGE"):
            r = rule(rule_id)
            for path in ("crates/app/src/chat/x_tests.rs", "crates/app/src/chat/x_tests_more.rs", "crates/app/src/tests_x.rs",
                         "crates/engine/src/fake_runner.rs", "crates/engine/src/fakes_git.rs",
                         "crates/engine/src/codex_testkit.rs", "crates/engine/src/git_fake.rs",
                         "crates/engine/benches/a.rs", "crates/engine/examples/a.rs", "crates/engine/tests/a.rs"):
                self.assertFalse(r.applies(path), f"{rule_id} {path}")
            self.assertTrue(r.applies("crates/engine/src/accounts/mod.rs"), rule_id)

    def test_a_multiline_string_in_a_test_module_does_not_end_the_skip(self):
        src = "#[cfg(test)]\nmod tests {\n    fn t() {\n        let s = r#\"{\n  \\\"a\\\": 1\n}\"#;\n    }\n    fn u() { assert!(t == Tool::Codex); Command::new(\"gh\"); }\n}\n"
        self.assertEqual(lint._tool_branch("crates/x/src/a.rs", src.splitlines(), Path(".")), [])
        self.assertEqual(lint._forge_call("crates/x/src/a.rs", src.splitlines(), Path(".")), [])

    def test_a_closure_returning_a_tool_is_not_a_branch(self):
        for line in ["let v = xs.iter().map(|t| Tool::Codex);", "let v = xs.iter().map(|_| \"claude\");",
                     "let v = xs.iter().filter(move |t| Tool::Codex.supports(t));"]:
            self.assertEqual(lint._tool_branch("crates/x/src/a.rs", [line], Path(".")), [], line)
        self.assertEqual(len(lint._tool_branch("crates/x/src/a.rs", ["let v = xs.iter().filter(|t| *t == Tool::Codex);"], Path("."))), 1)

    def test_inline_test_module_is_skipped_to_its_closing_brace(self):
        branch = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { assert!(t == Tool::Codex); }\n}\nfn g(t: Tool) -> bool { t == Tool::Claude }\n"
        self.assertEqual(hits("GUARD-TOOL-BRANCH", FEATURE, branch), [(6, TOOL_BRANCH_TEXT)])
        forge = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { Command::new(\"gh\"); }\n}\nfn g() { Command::new(\"gh\"); }\n"
        self.assertEqual(hits("GUARD-FORGE", "crates/engine/src/x.rs", forge), [(6, FORGE_TEXT)])


class ToolBranchTests(unittest.TestCase):
    def test_counts_one_per_reference(self):
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, TWO_ARMS)), 3)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, WITH_COMPARE)), 4)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, "Tool::Claude | Tool::Codex | Tool::Antigravity => 1,")), 3)

    def test_every_tool_enum_counts(self):
        for line in ("Source::Antigravity => x,", "Self::Claude => x,", "Kind::ClaudeCode(id) => x,",
                     "Kind::CodexRollout => x,", "if matches!(t, Agent::Notchling) {}", "if let Tool::Codex = t {}",
                     "while let Some(Tool::Codex) = rx.next() {}", "if Some(Tool::Codex) == t {}",
                     "if t == Some(Tool::Codex) {}", "    | Tool::Codex"):
            self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, line)), 1, line)

    def test_string_compares_count(self):
        for line in ('if name == "claude" {}', 'match s { "codex" => 1, _ => 0 }', 'if row.starts_with("agy:") {}',
                     'if "antigravity" != name {}', 'if path.contains("claude") {}',
                     'if name.eq_ignore_ascii_case("Codex") {}', 'if label == "Claude Code" {}', 'if a == "CODEX" {}'):
            self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, line)), 1, line)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", FEATURE, 'Some("codex") | Some("agy") => x,')), 2)

    def test_naming_a_tool_is_not_a_branch(self):
        text = ('fn f() { start(Tool::Codex); let t = Tool::Claude; let v = vec![Tool::Codex, Tool::Agy]; }\n'
                'fn g() { run("codex"); let a = x || Tool::PROVIDERS.is_empty(); }\n'
                'fn h() { let s = "Tool::Codex => 1"; }\n'
                'fn k() { tools::claude::read(); }\n')
        self.assertEqual(hits("GUARD-TOOL-BRANCH", FEATURE, text), [])

    def test_contract_is_allowed(self):
        self.assertFalse(rule("GUARD-TOOL-BRANCH").applies("crates/engine/src/contract/tool.rs"))

    def test_a_tools_own_place_is_exempt_only_for_that_tool(self):
        line = 'fn f(t: Tool) -> u8 { match t { Tool::Codex => 1, Tool::Claude => 2, _ => 0 } }\n'
        for path in ("crates/engine/src/tools/codex/children.rs", "crates/notchlingd/src/codex_cli.rs",
                     "crates/engine/src/codex.rs"):
            self.assertEqual(len(hits("GUARD-TOOL-BRANCH", path, line)), 1, path)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/app/src/claude/limits.rs", line)), 1)
        agent = 'fn f(t: Tool) -> u8 { match t { Tool::Notchling => 1, Tool::Claude => 2, _ => 0 } }\n'
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/agent/src/run.rs", agent)), 1)
        agy = 'fn f(t: &str) -> bool { t == "agy" || t == "codex" }\n'
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/app/src/agy/x.rs", agy)), 1)

    def test_a_folded_daemon_area_keeps_its_flat_name_for_the_owner(self):
        repo = make_repo({"crates/notchlingd-core/src/delegate/modules.rs": "", "crates/notchlingd-core/src/agy/modules.rs": ""})
        line = 'fn f(t: Tool) -> u8 { match t { Tool::Agy => 1, Tool::Claude => 2, _ => 0 } }\n'
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/notchlingd-core/src/delegate/agy_cli.rs", line, repo)), 2)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/notchlingd-core/src/agy/ops.rs", line, repo)), 1)
        self.assertEqual(len(hits("GUARD-TOOL-BRANCH", "crates/notchlingd-core/src/delegate/agy_cli.rs", line)), 1)

    def test_a_testkit_in_a_folder_is_a_test_file(self):
        for path in ("crates/notchlingd-core/src/git/testkit.rs", "crates/notchlingd/src/git_testkit.rs"):
            self.assertFalse(rule("GUARD-FORGE").applies(path), path)
            self.assertFalse(rule("GUARD-TOOL-BRANCH").applies(path), path)


class ForgeTests(unittest.TestCase):
    def test_direct_github_calls_count(self):
        for line in ('let out = Command::new("gh").arg("api").output();', 'const GH: &str = "/opt/homebrew/bin/gh";',
                     'let url = "https://api.github.com/repos";', 'format!("https://github.com/{owner}/{repo}/pull/{n}")',
                     'let raw = "https://raw.githubusercontent.com/a/b/main/x";', "let c = octocrab::instance();",
                     'if remote.starts_with("git@github.com:") {}', 'let cmd = format!("gh pr view {n}");',
                     'cmd.env("GH_TOKEN", token);'):
            self.assertEqual(len(hits("GUARD-FORGE", "crates/engine/src/x.rs", line)), 1, line)

    def test_counts_one_per_reference(self):
        for line, n in (('let a = Command::new("gh"); let b = Command::new("gh");', 2),
                        ('Command::new("gh").env("GH_HOST", h).arg("https://github.com/a/b");', 3)):
            self.assertEqual(len(hits("GUARD-FORGE", "crates/engine/src/x.rs", line)), n, line)

    def test_other_words_do_not_count(self):
        text = ('fn f() { let high = "high"; let v = vector(); let g = "github"; }\n'
                'fn g() { let x = "not gh"; let n = NIGH_TOKEN; }\n')
        self.assertEqual(hits("GUARD-FORGE", "crates/engine/src/x.rs", text), [])

    def test_adapter_is_allowed(self):
        r = rule("GUARD-FORGE")
        for path in ("crates/engine/src/forge/github/client.rs", "crates/engine/src/forge/github.rs"):
            self.assertFalse(r.applies(path), path)
        self.assertTrue(r.applies("crates/work/src/bots/merge.rs"))


class CoverageTests(unittest.TestCase):
    PATH = "crates/engine/src/contract/notchling/support.rs"
    GOOD = rule("GUARD-FEATURE-COVERAGE").good[1]
    PROVIDER = "pub mod support;\n\nimpl Provider for GeminiProvider {\n    fn tool(&self) -> Tool { Tool::Codex }\n}\n"

    def test_missing_deny_fails(self):
        self.assertEqual(hits("GUARD-FEATURE-COVERAGE", self.PATH, self.GOOD.replace("#![deny", "// #![deny")),
                         [(0, "no #![deny(clippy::wildcard_enum_match_arm)]")])

    def test_loosening_fails(self):
        for attr in ("#[allow(clippy::wildcard_enum_match_arm)]", "#[expect(clippy::wildcard_enum_match_arm)]",
                     "#[allow(clippy::restriction)]", "#[cfg_attr(test, warn(clippy::wildcard_enum_match_arm))]"):
            text = self.GOOD.replace("pub fn support", attr + "\npub fn support")
            self.assertEqual(len(hits("GUARD-FEATURE-COVERAGE", self.PATH, text)), 1, attr)

    def test_a_provider_folder_without_support_fails(self):
        path = "crates/engine/src/contract/gemini/mod.rs"
        self.assertEqual(hits("GUARD-FEATURE-COVERAGE", path, self.PROVIDER), [(0, NO_SUPPORT)])
        repo = make_repo({path: self.PROVIDER, "crates/engine/src/contract/gemini/support.rs": self.GOOD})
        self.assertEqual(hits("GUARD-FEATURE-COVERAGE", path, self.PROVIDER, repo), [])
        self.assertEqual(hits("GUARD-FEATURE-COVERAGE", "crates/engine/src/contract/subagents/mod.rs", "pub mod x;\n"), [])

    def test_applies_to_each_tools_folder_only(self):
        r = rule("GUARD-FEATURE-COVERAGE")
        for tool in ("claude", "codex", "antigravity", "notchling"):
            self.assertTrue(r.applies(f"crates/engine/src/contract/{tool}/support.rs"), tool)
            self.assertTrue(r.applies(f"crates/engine/src/contract/{tool}/mod.rs"), tool)
        self.assertFalse(r.applies("crates/engine/src/contract/support.rs"))
        self.assertFalse(r.applies("crates/engine/src/contract/codex/subagents.rs"))

    def test_repository_contract_files_pass(self):
        root = rules.PACKAGE_ROOT.parents[1]
        for tool in ("claude", "codex", "antigravity", "notchling"):
            for name in ("support.rs", "mod.rs"):
                path = f"crates/engine/src/contract/{tool}/{name}"
                if not (root / path).is_file():
                    continue
                lines = (root / path).read_text(encoding="utf-8").splitlines()
                self.assertEqual(rule("GUARD-FEATURE-COVERAGE").check(path, lines, root), [], path)


class PerFileBaselineTests(unittest.TestCase):
    def test_baseline_passes_and_a_new_reference_fails(self):
        repo = make_repo({FEATURE: TWO_ARMS})
        self.assertEqual(in_repo(repo, ["lint", "--write-baseline"])[0], 0)
        self.assertEqual(json.loads((repo / BASELINE).read_text())["entries"], [TOOL_ENTRY] * 3)
        self.assertEqual(in_repo(repo, ["lint"])[0], 0)
        commit(repo, {FEATURE: WITH_COMPARE})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn(f"{FEATURE}:8: GUARD-TOOL-BRANCH", out)
        self.assertIn("in this file on lines 3, 4, 8", out)

    def test_a_third_tool_in_the_same_arm_fails(self):
        repo = make_repo({FEATURE: TWO_ARMS})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: TWO_ARMS.replace("Tool::Antigravity =>", "Tool::Antigravity | Tool::Notchling =>")})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn(f"{FEATURE}:4: GUARD-TOOL-BRANCH", out)

    def test_moving_a_branch_within_the_file_passes(self):
        repo = make_repo({FEATURE: TWO_ARMS})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: "fn z() {}\n" + TWO_ARMS.replace("Tool::Codex", "Tool::Notchling")})
        self.assertEqual(in_repo(repo, ["lint"])[0], 0)

    def test_a_branch_in_another_file_fails(self):
        repo = make_repo({FEATURE: TWO_ARMS})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {"crates/app/src/notch/y.rs": ONE_ARM})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn("crates/app/src/notch/y.rs:3: GUARD-TOOL-BRANCH", out)

    def test_slack_fails_until_the_baseline_shrinks(self):
        repo = make_repo({FEATURE: TWO_ARMS})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: ONE_ARM})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn(f"GUARD-BASELINE: {FEATURE} has 1 GUARD-TOOL-BRANCH now and 3 in the baseline", out)
        self.assertIn("--update-baseline", out)
        self.assertEqual(in_repo(repo, ["lint", "--update-baseline"])[0], 0)
        self.assertEqual(json.loads((repo / BASELINE).read_text())["entries"], [TOOL_ENTRY])
        self.assertEqual(in_repo(repo, ["lint"])[0], 0)

    def test_a_deleted_file_is_slack_too(self):
        repo = make_repo({FEATURE: TWO_ARMS, "crates/engine/src/x.rs": 'fn f() { Command::new("gh"); }\n'})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {"crates/engine/src/x.rs": None})
        code, out = in_repo(repo, ["lint"])
        self.assertEqual(code, 1)
        self.assertIn("GUARD-BASELINE: crates/engine/src/x.rs has 0 GUARD-FORGE now and 1 in the baseline", out)

    def test_a_removed_branch_shrinks_the_baseline(self):
        repo = make_repo({FEATURE: TWO_ARMS, "crates/engine/src/x.rs": 'fn f() { Command::new("gh"); }\n'})
        in_repo(repo, ["lint", "--write-baseline"])
        commit(repo, {FEATURE: ONE_ARM, "crates/engine/src/x.rs": "fn f(forge: &dyn Forge) {}\n"})
        self.assertEqual(in_repo(repo, ["lint", "--update-baseline"])[0], 0)
        self.assertEqual(json.loads((repo / BASELINE).read_text())["entries"], [TOOL_ENTRY])

    def test_a_new_forge_call_cannot_enter_the_baseline(self):
        repo = make_repo({BASELINE: json.dumps({"entries": []}),
                          "crates/engine/src/x.rs": 'fn f() { Command::new("gh"); }\n'})
        code, out = in_repo(repo, ["lint", "--update-baseline"])
        self.assertEqual(code, 1)
        self.assertIn("GUARD-FORGE", out)


if __name__ == "__main__":
    unittest.main()
