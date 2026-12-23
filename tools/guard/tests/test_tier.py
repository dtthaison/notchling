import json
import os
import unittest
from dataclasses import replace
from pathlib import Path

from guard import tier
from guard.changes import Change
from guard.tier import (ConfigError, Reason, Size, Special, T0, T1, T2, Verdict, assess, classify, commit_counts,
                        default_rules, load_rules, parse_rules, special_changes, status_description,
                        summary_suffix, test_functions, to_json)
from tests.helpers import commit, git, head_of, make_repo


def chg(path, status="M", old=None, added=(), removed=(), binary=False):
    return Change(path, status, old, tuple((i + 1, l) for i, l in enumerate(added)), tuple(removed), binary)


def judge(*changes, rules=None, **kw):
    return classify(list(changes), rules or default_rules(), **kw)


def texts_of(base, head):
    return lambda side, path: base if side == "base" else head


RUST_BASE = "\n".join([
    "#[test]",
    "fn keeps() {",
    "    assert_eq!(1, 1);",
    "}",
    "",
    "#[test]",
    "fn loses() {",
    "    assert_eq!(2, 2);",
    "}",
    "",
])
RUST_HEAD = "\n".join([
    "#[test]",
    "fn keeps() {",
    "    assert_eq!(1, 1);",
    "    assert_eq!(3, 3);",
    "}",
    "",
    "#[test]",
    "fn loses() {",
    "    let x = 2;",
    "    println!(\"{}\", x);",
    "}",
    "",
])
RUST_CHANGE = dict(added=["    assert_eq!(3, 3);", "    let x = 2;", "    println!(\"{}\", x);"],
                   removed=["    assert_eq!(2, 2);"])

DART_BASE = "\n".join([
    "void main() {",
    "  test('adds', () {",
    "    expect(1 + 1, 2);",
    "  });",
    "  testWidgets('shows', (WidgetTester tester) async {",
    "    expect(find.text('a'), findsOneWidget);",
    "  });",
    "}",
    "",
])
DART_HEAD = "\n".join([
    "void main() {",
    "  test('adds', () {",
    "    expect(1 + 1, 2);",
    "    expect(2 + 2, 4);",
    "  });",
    "  testWidgets('shows', (WidgetTester tester) async {",
    "    await tester.pump();",
    "  });",
    "}",
    "",
])
DART_CHANGE = dict(added=["    expect(2 + 2, 4);", "    await tester.pump();"],
                   removed=["    expect(find.text('a'), findsOneWidget);"])

PY_BASE = "\n".join([
    "class T(unittest.TestCase):",
    "    def test_a(self):",
    "        self.assertEqual(1, 1)",
    "",
    "    def test_b(self):",
    "        assert 2 == 2",
    "",
])
PY_HEAD = "\n".join([
    "class T(unittest.TestCase):",
    "    def test_a(self):",
    "        self.assertEqual(1, 1)",
    "        self.assertTrue(True)",
    "",
    "    def test_b(self):",
    "        pass",
    "",
])
PY_CHANGE = dict(added=["        self.assertTrue(True)", "        pass"], removed=["        assert 2 == 2"])

EXAMPLE = json.dumps({
    "version": 1,
    "branch": "main",
    "main": "main",
    "approvers": ["dtthaison"],
    "reviewerApp": "notchling-reviewer",
    "authorApps": ["notchling-agents"],
    "tiers": {
        "t0": ["docs/**", "!docs/local/**", "README.md"],
        "t2": ["crates/extra/**"],
        "t0NewOnly": ["changes/*.md", "!changes/README.md"],
        "tests": ["crates/*/tests/**", "apps/flutter/test/**"],
        "generated": ["Cargo.lock", "**/fixtures/**"],
    },
    "capabilities": {"t2": ["CAP-EXTRA"], "t1WithAck": ["CAP-PROCESS"]},
    "size": {"t0Lines": 200, "t1Lines": 500, "t1Files": 10, "t1Commits": 2},
    "bugRepro": {"labels": ["bug"]},
    "checks": ["rust-test", "phone-test"],
    "train": {"max": 5},
    "quarantine": {"file": ".notchling/quarantine.json"},
    "sampling": {"rate": 0.1},
})


class PathTierTests(unittest.TestCase):
    def test_docs_only_is_t0(self):
        v = judge(chg("docs/a.md", added=["hello"]))
        self.assertEqual(v.tier, T0)
        self.assertEqual(v.reasons, ["only T0 paths and new tests (1 lines)"])

    def test_readme_and_locales_are_t0(self):
        self.assertEqual(judge(chg("README.md"), chg("locales/en/app.ftl"), chg("docs/sub/b.md", "D")).tier, T0)

    def test_docs_local_is_not_t0(self):
        self.assertEqual(judge(chg("docs/local/x.md")).tier, T1)

    def test_no_changes_is_t0(self):
        v = judge()
        self.assertEqual((v.tier, v.reasons), (T0, ["no changes"]))

    def test_docs_notes_is_t2(self):
        v = judge(chg("docs/notes/x.md"))
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 FLOOR: docs/notes/x.md"]))

    def test_floor_and_t2_paths(self):
        for path in (".github/workflows/x.yml", "Cargo.lock", "crates/x/Cargo.toml", "build.rs",
                     ".notchling/delivery.json", ".notchling/quarantine.json", "AGENTS.md",
                     "crates/engine/AGENTS.md", "apps/flutter/CLAUDE.md", "vendor/gpui/x.rs", "protocol/x.json",
                     "crates/engine/src/vault/a.rs", "crates/cluster/src/worker_switch_tests.rs",
                     "crates/cluster-net/src/lib.rs", "tools/guard/guard/x.py",
                     "apps/flutter/pubspec.yaml", "apps/flutter/package-lock.json", "locales/en/consent.ftl",
                     "crates/notchlingd/src/hook_cmd.rs", "docs/decisions/0001.md", "crates/x/migrations/1.sql"):
            with self.subTest(path=path):
                self.assertEqual(judge(chg(path, "A")).tier, T2)

    def test_floor_reason_names_the_rule(self):
        self.assertEqual(judge(chg(".github/a.yml")).reasons, ["T2 FLOOR: .github/a.yml"])

    def test_plain_code_is_t1(self):
        v = judge(chg("crates/app/src/a.rs", added=["let a = 1;"]))
        self.assertEqual((v.tier, v.reasons), (T1, ["T1 CODE: crates/app/src/a.rs"]))

    def test_changes_note_new_is_t0_but_edit_is_t1(self):
        self.assertEqual(judge(chg("changes/1.md", "A", added=["note"])).tier, T0)
        self.assertEqual(judge(chg("changes/1.md", "M", added=["note"])).tier, T1)

    def test_changes_readme_is_t2(self):
        self.assertEqual(judge(chg("changes/README.md", "A")).tier, T2)

    def test_new_test_file_is_t0(self):
        self.assertEqual(judge(chg("crates/engine/tests/new.rs", "A", added=["assert!(true);"])).tier, T0)
        self.assertEqual(judge(chg("crates/app/src/chat_tests.rs", "A", added=["x"])).tier, T0)
        self.assertEqual(judge(chg("apps/flutter/test/a_test.dart", "A", added=["x"])).tier, T0)
        self.assertEqual(judge(chg("crates/notchlingd/src/op_kinds/new.rs", "A", added=["x"])).tier, T0)

    def test_case_games_do_not_escape_a_t2_path(self):
        self.assertEqual(judge(chg("Docs/Notes/x.md", "A")).tier, T2)
        self.assertEqual(judge(chg(".GitHub/workflows/x.yml", "A")).tier, T2)
        self.assertEqual(judge(chg("CRATES/ENGINE/SRC/VAULT/a.rs", "A")).tier, T2)

    def test_case_variant_of_a_t0_path_is_not_t0(self):
        self.assertEqual(judge(chg("Docs/a.md")).tier, T1)

    def test_rename_out_of_a_t2_path_counts_the_old_path(self):
        v = judge(chg("docs/new.md", "R", old="docs/notes/old.md"))
        self.assertEqual(v.tier, T2)
        self.assertIn("T2 FLOOR: docs/notes/old.md", v.reasons)

    def test_rename_into_a_t2_path_counts_the_new_path(self):
        self.assertEqual(judge(chg("AGENTS.md", "R", old="docs/a.md")).tier, T2)

    def test_rename_from_docs_to_code_is_t1(self):
        self.assertEqual(judge(chg("crates/app/src/a.rs", "R", old="docs/a.md")).tier, T1)

    def test_rename_inside_docs_is_t0(self):
        self.assertEqual(judge(chg("docs/b.md", "R", old="docs/a.md")).tier, T0)

    def test_binary_code_is_t2_but_asset_follows_the_paths(self):
        self.assertEqual(judge(chg("crates/app/src/x.bin", binary=True)).reasons, ["T2 BINARY: crates/app/src/x.bin"])
        self.assertEqual(judge(chg("assets/a.png", binary=True)).tier, T1)
        self.assertEqual(judge(chg("docs/a.png", binary=True)).tier, T0)

    def test_broken_config_is_t2(self):
        v = judge(chg("docs/a.md"), rules=replace(default_rules(), broken="bad json", source="main"))
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 DELIVERY-CONFIG: bad json"]))
        self.assertEqual(v.rules_source, "main")

    def test_reasons_keep_only_the_final_tier(self):
        v = judge(chg("crates/app/src/a.rs"), chg(".github/a.yml"))
        self.assertEqual(v.reasons, ["T2 FLOOR: .github/a.yml"])

    def test_reasons_are_capped_per_rule(self):
        v = judge(*[chg(f"crates/app/src/f{i}.rs") for i in range(10)])
        self.assertEqual(v.tier, T1)
        self.assertEqual(len(v.reasons), 9)
        self.assertEqual(v.reasons[-1], "T1 CODE: (+2 more)")

    def test_duplicate_reasons_are_listed_once(self):
        v = judge(chg("docs/notes/x.md", "R", old="docs/notes/x.md"))
        self.assertEqual(v.reasons, ["T2 FLOOR: docs/notes/x.md"])


class TestEditTests(unittest.TestCase):
    path = "crates/engine/tests/chat.rs"

    def test_rewritten_assertion_keeps_the_count_and_is_t1(self):
        v = judge(chg(self.path, added=["assert_eq!(a, 2);"], removed=["assert_eq!(a, 1);"]))
        self.assertEqual((v.tier, v.reasons), (T1, [f"T1 TEST-EDIT: {self.path}"]))

    def test_dropping_an_assertion_is_t2(self):
        v = judge(chg(self.path, added=["assert_eq!(a, 2);"], removed=["assert_eq!(a, 1);", "assert!(b);"]))
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.reasons, [f"T2 WEAK-ASSERT-REMOVED: {self.path}: assertion lines 2 -> 1"])

    def test_deleted_test_is_t2(self):
        v = judge(chg(self.path, "D"))
        self.assertEqual(v.reasons, [f"T2 WEAK-ASSERT-REMOVED: {self.path} deleted"])

    def test_adding_assertions_is_t1(self):
        self.assertEqual(judge(chg(self.path, added=["assert!(x);", "assert!(y);"])).tier, T1)

    def test_editing_a_fixture_without_assertions_is_t1(self):
        self.assertEqual(judge(chg("crates/engine/tests/fixtures/a.jsonl", added=["{}"], removed=["[]"])).tier, T1)

    def test_renamed_test_keeps_checking_the_count(self):
        v = judge(chg("crates/engine/tests/b.rs", "R", old=self.path, removed=["assert!(a);"]))
        self.assertEqual(v.tier, T2)

    def test_test_function_that_loses_all_assertions_rust(self):
        c = chg("crates/engine/tests/chat.rs", **RUST_CHANGE)
        self.assertEqual(judge(c).tier, T1)
        v = judge(c, texts=texts_of(RUST_BASE, RUST_HEAD))
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.reasons, ["T2 WEAK-ASSERT-REMOVED: crates/engine/tests/chat.rs: "
                                     "test fn loses has no assertion left"])

    def test_test_function_that_loses_all_assertions_dart(self):
        c = chg("apps/flutter/test/a_test.dart", **DART_CHANGE)
        self.assertEqual(judge(c).tier, T1)
        v = judge(c, texts=texts_of(DART_BASE, DART_HEAD))
        self.assertEqual(v.tier, T2)
        self.assertIn("test fn shows has no assertion left", v.reasons[0])

    def test_test_function_that_loses_all_assertions_python(self):
        c = chg("tools/other/tests/test_x.py", **PY_CHANGE)
        self.assertEqual(judge(c).tier, T1)
        v = judge(c, texts=texts_of(PY_BASE, PY_HEAD))
        self.assertEqual(v.tier, T2)
        self.assertIn("test fn test_b has no assertion left", v.reasons[0])

    def test_function_check_passes_when_every_test_keeps_an_assertion(self):
        head = RUST_HEAD.replace("let x = 2;", "assert_eq!(x(), 2);")
        c = chg("crates/engine/tests/chat.rs", added=["    assert_eq!(3, 3);", "    assert_eq!(x(), 2);"],
                removed=["    assert_eq!(2, 2);"])
        self.assertEqual(judge(c, texts=texts_of(RUST_BASE, head)).tier, T1)

    def test_function_check_ignores_files_missing_on_a_side(self):
        c = chg("crates/engine/tests/chat.rs", **RUST_CHANGE)
        self.assertEqual(judge(c, texts=lambda side, path: None).tier, T1)


class TestFunctionParsingTests(unittest.TestCase):
    def test_rust_braces_in_strings_and_chars(self):
        text = "\n".join([
            "#[test]", "fn a() {", "    let s = \"}\";", "    assert!(s.len() == 1);", "}",
            "#[tokio::test]", "async fn b() {", "    let c = '{';", "    assert_eq!(c, '{');", "}",
            "fn helper() { assert!(true); }",
        ])
        self.assertEqual(test_functions("a.rs", text), {"a": 1, "b": 1})

    def test_rust_lifetimes_and_raw_strings(self):
        text = "\n".join([
            "#[test]", "fn a<'x>(v: &'x str) {", "    let r = r#\"}\"#;", "    assert!(!r.is_empty());", "}",
        ])
        self.assertEqual(test_functions("a.rs", text), {"a": 1})

    def test_rust_duplicate_names_get_suffixes(self):
        text = "#[test]\nfn a() {\n    assert!(1);\n}\n#[test]\nfn a() {\n}\n#[test]\nfn a() {\n}\n"
        self.assertEqual(test_functions("a.rs", text), {"a": 1, "a#2": 0, "a#3": 0})

    def test_rust_comment_braces_are_ignored(self):
        text = "#[test]\nfn a() {\n    // }\n    assert!(true);\n}\n"
        self.assertEqual(test_functions("a.rs", text), {"a": 1})

    def test_dart_expression_bodied_tests_are_skipped(self):
        text = "void main() {\n  test('x', () => expect(1, 1));\n  test('y', () {\n    expect(1, 1);\n  });\n}\n"
        self.assertEqual(test_functions("a_test.dart", text), {"y": 1})

    def test_python_signature_over_several_lines(self):
        text = "def test_a(\n    x,\n):\n    assert x\n\ndef test_b():\n    pass\n"
        self.assertEqual(test_functions("t.py", text), {"test_a": 1, "test_b": 0})

    def test_other_extensions_have_no_functions(self):
        self.assertEqual(test_functions("a.swift", "func testA() { XCTAssertTrue(true) }"), {})


class CapabilityTests(unittest.TestCase):
    def test_cap_network_is_t2(self):
        v = judge(chg("crates/app/src/net.rs", added=["let c = reqwest::Client::new();"]))
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.reasons, ["T2 CAP-NETWORK: crates/app/src/net.rs:1 let c = reqwest::Client::new();"])

    def test_cap_process_is_t1_and_needs_acknowledgement(self):
        v = judge(chg("crates/app/src/p.rs", added=["let c = Command::new(prog);"]))
        self.assertEqual(v.tier, T1)
        self.assertIn("T1 CAP-PROCESS: crates/app/src/p.rs:1 let c = Command::new(prog); (needs acknowledgement)",
                      v.reasons)

    def test_cap_filewrite_is_t1(self):
        v = judge(chg("crates/app/src/w.rs", added=["std::fs::write(p, b)?;"]))
        self.assertEqual(v.tier, T1)

    def test_unknown_capability_rule_fails_closed(self):
        rules = replace(default_rules(), caps_t2=frozenset(), caps_t1_ack=frozenset())
        v = judge(chg("crates/app/src/net.rs", added=["let c = reqwest::Client::new();"]), rules=rules)
        self.assertEqual(v.tier, T2)

    def test_capability_in_a_new_test_file_still_counts(self):
        v = judge(chg("crates/engine/tests/p.rs", "A", added=["let c = Command::new(prog);"]))
        self.assertEqual(v.tier, T1)

    def test_skip_is_t2(self):
        v = judge(chg("crates/app/src/a.rs", added=["#[ignore]"]))
        self.assertEqual(v.tier, T2)
        self.assertIn("T2 WEAK-SKIP: crates/app/src/a.rs:1 #[ignore]", v.reasons)

    def test_skip_in_a_new_test_file_is_t2(self):
        self.assertEqual(judge(chg("crates/engine/tests/n.rs", "A", added=["#[ignore]"])).tier, T2)

    def test_unicode_is_t2_even_in_docs(self):
        v = judge(chg("docs/a.md", added=["sa​fe"]))
        self.assertEqual(v.tier, T2)
        self.assertTrue(v.reasons[0].startswith("T2 WEAK-UNICODE: docs/a.md:1"))

    def test_the_weakening_test_edit_rule_is_not_a_reason_on_its_own(self):
        v = judge(chg("crates/engine/tests/chat.rs", added=["assert!(a);"], removed=["assert!(a);"]))
        self.assertEqual(v.tier, T1)

    def test_specials_are_t2(self):
        for kind in ("symlink", "submodule", "mode"):
            with self.subTest(kind=kind):
                v = judge(chg("docs/a.md"), specials=[Special("link", kind)])
                self.assertEqual((v.tier, v.reasons), (T2, [f"T2 SPECIAL-{kind.upper()}: link"]))

    def test_guard_reasons_are_t2(self):
        v = judge(chg("docs/a.md"), guard_reasons=["CASE-COLLISION: a vs b", "something odd happened"])
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.reasons, ["T2 CASE-COLLISION: a vs b", "T2 GUARD: something odd happened"])


class SizeTests(unittest.TestCase):
    def test_t0_over_300_lines_is_t1(self):
        v = judge(chg("docs/a.md", added=["x"] * 301))
        self.assertEqual((v.tier, v.reasons), (T1, ["T1 SIZE: T0 change of 301 lines (over 300)"]))
        self.assertEqual(judge(chg("docs/a.md", added=["x"] * 300)).tier, T0)

    def test_removed_lines_count(self):
        self.assertEqual(judge(chg("docs/a.md", added=["x"] * 150, removed=["y"] * 151)).tier, T1)

    def test_t1_over_400_lines_is_t2(self):
        v = judge(chg("crates/app/src/a.rs", added=["let a = 1;"] * 401))
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.reasons, ["T2 SIZE: 401 lines, 1 files (over 400 lines or 20 files)"])
        self.assertEqual(judge(chg("crates/app/src/a.rs", added=["let a = 1;"] * 400)).tier, T1)

    def test_t0_far_over_the_limit_climbs_to_t2(self):
        self.assertEqual(judge(chg("docs/a.md", added=["x"] * 500)).tier, T2)

    def test_more_than_20_files_is_t2(self):
        many = [chg(f"crates/app/src/f{i}.rs", added=["let a = 1;"]) for i in range(21)]
        self.assertEqual(judge(*many).tier, T2)
        self.assertEqual(judge(*many[:20]).tier, T1)

    def test_generated_files_do_not_count(self):
        v = judge(chg("crates/app/src/a.rs", added=["let a = 1;"] * 10),
                  chg("crates/engine/tests/fixtures/big.json", added=["{}"] * 5000, removed=["[]"]),
                  chg("crates/locale/src/generated/t.rs", added=["x"] * 900))
        self.assertEqual((v.lines, v.files), (10, 1))
        self.assertEqual(v.tier, T1)

    def test_new_test_files_do_not_count(self):
        v = judge(chg("crates/app/src/a.rs", added=["let a = 1;"] * 300),
                  chg("crates/engine/tests/new.rs", "A", added=["assert!(a);"] * 500),
                  chg("changes/9.md", "A", added=["x"] * 50))
        self.assertEqual((v.lines, v.files), (300, 1))
        self.assertEqual(v.tier, T1)

    def test_a_t2_lockfile_with_small_code_is_still_t2(self):
        v = judge(chg("Cargo.lock", added=["x"] * 10), chg("crates/app/src/a.rs", added=["let a = 1;"] * 100))
        self.assertEqual(v.tier, T2)
        self.assertEqual(v.lines, 100)

    def test_more_than_three_commits_is_t2(self):
        v = judge(chg("docs/a.md"), commits=4)
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 COMMITS: 4 commits"]))
        self.assertEqual(judge(chg("docs/a.md"), commits=3).tier, T0)
        self.assertEqual(judge(chg("crates/app/src/a.rs"), commits=3).tier, T1)

    def test_a_merge_commit_is_t2(self):
        v = judge(chg("docs/a.md"), commits=2, merges=1)
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 COMMITS: a merge commit inside the branch"]))

    def test_commits_and_lines_are_reported(self):
        v = judge(chg("crates/app/src/a.rs", added=["a", "b"]), commits=2)
        self.assertEqual((v.lines, v.files, v.commits), (2, 1, 2))


class ConfigTests(unittest.TestCase):
    def test_the_example_is_accepted(self):
        r = parse_rules(EXAMPLE, "main")
        self.assertEqual(r.source, "main")
        self.assertIsNone(r.broken)
        self.assertEqual(r.t0, ("docs/**", "!docs/local/**", "README.md"))
        self.assertEqual(r.t0_new_only, ("changes/*.md", "!changes/README.md"))
        self.assertEqual(r.tests, ("crates/*/tests/**", "apps/flutter/test/**"))
        self.assertEqual(r.generated, ("Cargo.lock", "**/fixtures/**"))
        self.assertEqual(r.t2, tier.DEFAULT_T2 + ("crates/extra/**",))
        self.assertEqual(r.caps_t2, tier.DEFAULT_CAPS_T2 | {"CAP-EXTRA"})
        self.assertEqual(r.caps_t1_ack, frozenset({"CAP-PROCESS"}))
        self.assertEqual(r.size, Size(t0_lines=200, t1_lines=400, t1_files=10, t1_commits=2))

    def test_mains_own_delivery_config_parses(self):
        root = Path(__file__).resolve().parents[3]
        text = (root / ".notchling" / "delivery.json").read_text()
        r = parse_rules(text, "main")
        self.assertIsNone(r.broken)
        self.assertEqual(r.source, "main")

    def test_the_delivery_app_and_phase_keys_are_accepted(self):
        text = json.dumps({"phase": 1, "deliveryAppId": "123", "deliveryAppKey": "delivery-app-key"})
        self.assertIsNone(parse_rules(text, "main").broken)

    def test_an_empty_object_is_the_defaults(self):
        self.assertEqual(parse_rules("{}", "main"), replace(default_rules(), source="main"))

    def test_config_adds_a_t2_path(self):
        r = parse_rules(EXAMPLE, "main")
        self.assertEqual(judge(chg("crates/extra/a.rs"), rules=r).tier, T2)
        self.assertEqual(judge(chg("crates/extra/a.rs")).tier, T1)

    def test_bad_configs_are_rejected(self):
        bad = {
            "not json": "{ nope",
            "not an object": "[]",
            "unknown top key": '{"foo": 1}',
            "unknown tiers key": '{"tiers": {"t3": []}}',
            "tiers not an object": '{"tiers": []}',
            "tier value not a list": '{"tiers": {"t0": "docs/**"}}',
            "tier item not a string": '{"tiers": {"t2": [1]}}',
            "t2 negation": '{"tiers": {"t2": ["!docs/**"]}}',
            "unknown capabilities key": '{"capabilities": {"t3": []}}',
            "capability not a list": '{"capabilities": {"t2": "CAP-X"}}',
            "unknown size key": '{"size": {"bogus": 1}}',
            "negative size": '{"size": {"t0Lines": -1}}',
            "string size": '{"size": {"t0Lines": "300"}}',
            "float size": '{"size": {"t0Lines": 1.5}}',
            "bool size": '{"size": {"t0Lines": true}}',
            "wrong version": '{"version": 2}',
            "bool version": '{"version": true}',
        }
        for name, text in bad.items():
            with self.subTest(name):
                with self.assertRaises(ConfigError):
                    parse_rules(text, "main")

    def test_config_cannot_remove_a_default_t2_path(self):
        r = parse_rules('{"tiers": {"t0": ["tools/guard/**", "docs/notes/**"], "t2": []}}', "main")
        self.assertEqual(judge(chg("tools/guard/guard/x.py"), rules=r).tier, T2)
        self.assertEqual(judge(chg("docs/notes/x.md"), rules=r).tier, T2)

    def test_config_cannot_remove_the_floor(self):
        r = parse_rules('{"tiers": {"t0": ["**"], "tests": ["**"], "t0NewOnly": ["**"], "generated": ["**"]}}', "main")
        for path in ("Cargo.lock", ".github/workflows/x.yml", ".notchling/delivery.json", "crates/x/Cargo.toml"):
            with self.subTest(path=path):
                self.assertEqual(judge(chg(path, "A"), rules=r).tier, T2)

    def test_the_hard_floor_holds_against_t0_t1_and_a_catch_all(self):
        r = parse_rules('{"tiers": {"t0": ["**"], "t1": ["**"], "t2": ["**"], "tests": ["**"]}}', "main")
        for path in ("docs/notes/x.md", "docs/decisions/0001-a.md", "protocol/agentconsole.v1.json",
                     "crates/engine/src/app_update/feed.rs", "crates/app/src/accounts/flows.rs",
                     "crates/work/src/checks/gate.rs", ".github/rulesets/main.json", "AGENTS.md", "CLAUDE.md",
                     ".claude/settings.json", ".notchling/delivery.json", "crates/x/src/keychain.rs",
                     "crates/x/src/token_store.rs", "crates/notchlingd/src/delivery_gate.rs",
                     "crates/notchlingd-core/src/vault/ops.rs", "crates/notchlingd-bots/src/bots/ops_tests.rs",
                     "crates/notchlingd/src/daemon/routes_tests.rs", "crates/notchlingd/src/daemon/wiring_checks.rs",
                     ".notchling/checks.json", "tools/guard/zones.json", "docs/goals.md", "docs/rules.md",
                     "tools/flaky-tests.txt"):
            with self.subTest(path=path):
                self.assertEqual(judge(chg(path), rules=r).tier, T2)

    def test_t1_paths_and_a_catch_all_t2(self):
        root = Path(__file__).resolve().parents[3]
        r = parse_rules((root / ".notchling" / "delivery.json").read_text(), "main")
        self.assertTrue(r.rest_t2)
        self.assertNotIn("**", r.t2)
        cases = {"docs/a.md": T0, "locales/en/mac/chat.ftl": T0, "changes/a.md": T0,
                 "crates/engine/src/x_tests.rs": T0, "apps/flutter/test/a_test.dart": T0,
                 "crates/app/src/chat/view.rs": T1, "crates/kit/src/button.rs": T1,
                 "crates/engine/src/x.rs": T2, "docs/notes/a.md": T2, "docs/decisions/0001-a.md": T2,
                 "crates/app/src/welcome/updates.rs": T2, "crates/kit/Cargo.toml": T2}
        for path, want in cases.items():
            with self.subTest(path=path):
                self.assertEqual(judge(chg(path), rules=r).tier, want)
        self.assertIn("T1 T1-PATH: crates/app/src/chat/view.rs",
                      judge(chg("crates/app/src/chat/view.rs"), rules=r).reasons)
        self.assertIn("T2 T2-REST: crates/engine/src/x.rs", judge(chg("crates/engine/src/x.rs"), rules=r).reasons)

    def test_a_t0_listed_test_that_loses_assertions_is_still_t2(self):
        r = parse_rules('{"tiers": {"t0": ["crates/**/*_tests.rs"], "t2": ["**"]}}', "main")
        weak = chg("crates/engine/src/x_tests.rs", "M", removed=("    assert_eq!(1, 1);",))
        self.assertEqual(judge(weak, rules=r).tier, T2)
        self.assertEqual(judge(chg("crates/engine/src/x_tests.rs", "D"), rules=r).tier, T2)

    def test_an_ignored_test_or_a_rewritten_golden_is_t2_even_when_listed_t0(self):
        root = Path(__file__).resolve().parents[3]
        r = parse_rules((root / ".notchling" / "delivery.json").read_text(), "main")
        ignored = chg("crates/engine/src/x_tests.rs", "M", added=("    #[ignore]",))
        self.assertEqual(judge(ignored, rules=r).tier, T2)
        golden = "crates/notchlingd/tests/golden/agent-paths.json"
        self.assertIn(f"T2 GOLDEN-REWRITE: {golden}", judge(chg(golden), rules=r).reasons)
        self.assertEqual(judge(chg("crates/app/tests/goldens/a.png", "R", old="crates/app/tests/goldens/b.png"),
                               rules=r).tier, T2)
        self.assertEqual(judge(chg(golden, "A"), rules=r).tier, T0)

    def test_a_golden_outside_a_golden_folder_is_t2_when_rewritten(self):
        r = parse_rules('{"tiers": {"t1": ["crates/**"]}}', "main")
        for path in ("crates/transcript/src/search/hybrid_golden.json", "crates/x/tests/shots_golden.png",
                     "crates/x/src/parse.golden"):
            with self.subTest(path=path):
                self.assertIn(f"T2 GOLDEN-REWRITE: {path}", judge(chg(path), rules=r).reasons)
                self.assertEqual(judge(chg(path, "A"), rules=r).tier, T1)
        self.assertEqual(judge(chg("crates/app/src/golden_ratio.rs"), rules=r).tier, T1)

    def test_config_cannot_raise_the_size_limits(self):
        r = parse_rules('{"size": {"t0Lines": 9999, "t1Lines": 9999, "t1Files": 999, "t1Commits": 99}}', "main")
        self.assertEqual(r.size, Size())

    def test_config_can_lower_the_size_limits(self):
        r = parse_rules('{"size": {"t0Lines": 10}}', "main")
        self.assertEqual(r.size, replace(Size(), t0_lines=10))
        self.assertEqual(judge(chg("docs/a.md", added=["x"] * 11), rules=r).tier, T1)

    def test_capabilities_t2_is_a_union(self):
        r = parse_rules('{"capabilities": {"t2": ["CAP-EXTRA"]}}', "main")
        self.assertEqual(r.caps_t2, tier.DEFAULT_CAPS_T2 | {"CAP-EXTRA"})
        self.assertEqual(r.caps_t1_ack, tier.DEFAULT_CAPS_T1_ACK)

    def test_t1_with_ack_replaces_but_never_holds_a_t2_rule(self):
        r = parse_rules('{"capabilities": {"t1WithAck": ["CAP-NETWORK", "CAP-PROCESS"]}}', "main")
        self.assertEqual(r.caps_t1_ack, frozenset({"CAP-PROCESS"}))
        v = judge(chg("crates/app/src/net.rs", added=["let c = reqwest::Client::new();"]), rules=r)
        self.assertEqual(v.tier, T2)

    def test_a_rule_added_to_t2_leaves_the_acknowledgement_list(self):
        r = parse_rules('{"capabilities": {"t2": ["CAP-PROCESS"]}}', "main")
        self.assertEqual(r.caps_t1_ack, frozenset({"CAP-FILEWRITE"}))
        self.assertEqual(judge(chg("crates/app/src/p.rs", added=["let c = Command::new(prog);"]), rules=r).tier, T2)


class RenderTests(unittest.TestCase):
    def verdict(self, reasons, t=T2):
        return Verdict(t, reasons, 12, 3, 2, "main")

    def test_summary_suffix(self):
        self.assertEqual(summary_suffix(self.verdict([], T1)), " · tier T1 (shadow)")

    def test_status_description_drops_the_tier_from_the_first_reason(self):
        self.assertEqual(status_description(self.verdict(["T2 FLOOR: .github/a.yml"])),
                         "T2 (shadow): FLOOR: .github/a.yml")

    def test_status_description_counts_the_rest(self):
        self.assertEqual(status_description(self.verdict(["T2 FLOOR: a", "T2 FLOOR: b", "T2 CODE: c"])),
                         "T2 (shadow): FLOOR: a (+2 more)")

    def test_status_description_without_reasons(self):
        self.assertEqual(status_description(self.verdict([], T0)), "T0 (shadow)")

    def test_status_description_fits_140_characters(self):
        text = status_description(self.verdict(["T2 FLOOR: " + "x" * 400, "T2 FLOOR: b"]))
        self.assertEqual(len(text), 140)
        self.assertTrue(text.endswith("…" + " (+1 more)"))
        self.assertTrue(text.startswith("T2 (shadow): FLOOR: xxx"))

    def test_t0_reason_has_no_tier_prefix_to_drop(self):
        self.assertEqual(status_description(self.verdict(["only T0 paths and new tests (3 lines)"], T0)),
                         "T0 (shadow): only T0 paths and new tests (3 lines)")

    def test_to_json(self):
        self.assertEqual(to_json(self.verdict(["T2 FLOOR: a"])),
                         {"tier": "T2", "reasons": ["T2 FLOOR: a"], "lines": 12, "files": 3, "commits": 2,
                          "rulesSource": "main", "shadow": True})

    def test_reason_string(self):
        self.assertEqual(str(Reason(T1, "CODE", "a.rs")), "T1 CODE: a.rs")

    def test_rule_of(self):
        self.assertEqual(tier.rule_of("T2 FLOOR: a"), "FLOOR")
        self.assertEqual(tier.rule_of("T2 CAP-NETWORK: a"), "CAP-NETWORK")
        self.assertEqual(tier.rule_of("only T0 paths"), "OTHER")


def delivery_json(**size):
    return json.dumps({"version": 1, "size": size})


class LoadRulesTests(unittest.TestCase):
    def test_no_ref_is_the_built_in_rules(self):
        self.assertEqual(load_rules(make_repo({"a": "1\n"}), None), default_rules())

    def test_the_ref_wins_over_the_working_tree_and_the_branch_head(self):
        repo = make_repo({".notchling/delivery.json": delivery_json(t1Files=5)})
        git(repo, "checkout", "-q", "-b", "pr")
        commit(repo, {".notchling/delivery.json": delivery_json(t1Files=18)})
        (repo / ".notchling/delivery.json").write_text(delivery_json(t1Files=1))
        r = load_rules(repo, "main")
        self.assertEqual((r.size.t1_files, r.source, r.broken), (5, "main", None))
        self.assertEqual(load_rules(repo, "pr").size.t1_files, 18)

    def test_a_missing_file_is_the_defaults_with_the_ref_as_source(self):
        r = load_rules(make_repo({"a": "1\n"}), "main")
        self.assertEqual(r, replace(default_rules(), source="main"))

    def test_invalid_json_on_the_ref_is_broken(self):
        r = load_rules(make_repo({".notchling/delivery.json": "{ nope"}), "main")
        self.assertIsNotNone(r.broken)
        self.assertEqual(r.source, "main")
        self.assertEqual(judge(chg("docs/a.md"), rules=r).reasons[0][:20], "T2 DELIVERY-CONFIG: ")

    def test_an_unknown_key_on_the_ref_is_broken(self):
        r = load_rules(make_repo({".notchling/delivery.json": '{"nope": 1}'}), "main")
        self.assertIn("nope", r.broken)

    def test_an_unresolvable_ref_is_broken(self):
        r = load_rules(make_repo({"a": "1\n"}), "origin/nothing")
        self.assertIsNotNone(r.broken)
        self.assertEqual(judge(chg("docs/a.md"), rules=r).tier, T2)

    def test_a_ref_that_looks_like_an_option_is_broken(self):
        self.assertIsNotNone(load_rules(make_repo({"a": "1\n"}), "--output=x").broken)

    def test_a_repo_that_is_not_a_repo_is_broken_not_raised(self):
        import tempfile

        self.assertIsNotNone(load_rules(Path(tempfile.mkdtemp()), "main").broken)


class AssessTests(unittest.TestCase):
    def repo(self):
        return make_repo({"docs/a.md": "1\n", "crates/app/src/a.rs": "fn a() {}\n", "build.sh": "echo 1\n"})

    def judged(self, repo, base, head, rules=None):
        return assess(repo, base, head, rules or default_rules())

    def test_docs_only_commit_is_t0(self):
        repo = self.repo()
        base = head_of(repo)
        head = commit(repo, {"docs/a.md": "2\n"})
        v = self.judged(repo, base, head)
        self.assertEqual((v.tier, v.lines, v.files, v.commits), (T0, 2, 1, 1))

    def test_code_commit_is_t1(self):
        repo = self.repo()
        base = head_of(repo)
        head = commit(repo, {"crates/app/src/a.rs": "fn a() { 1; }\n"})
        self.assertEqual(self.judged(repo, base, head).tier, T1)

    def test_commits_are_counted(self):
        repo = self.repo()
        base = head_of(repo)
        commit(repo, {"docs/a.md": "2\n"})
        head = commit(repo, {"docs/a.md": "3\n"})
        self.assertEqual(commit_counts(repo, base, head), (2, 0))
        v = self.judged(repo, base, head)
        self.assertEqual((v.tier, v.commits), (T0, 2))

    def test_four_commits_make_t2(self):
        repo = self.repo()
        base = head_of(repo)
        for n in range(4):
            head = commit(repo, {"docs/a.md": f"n{n}\n"})
        v = self.judged(repo, base, head)
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 COMMITS: 4 commits"]))

    def test_the_commit_counts_can_be_given(self):
        repo = self.repo()
        base = head_of(repo)
        commit(repo, {"docs/a.md": "2\n"})
        head = commit(repo, {"docs/a.md": "3\n"})
        v = assess(repo, base, head, default_rules(), commits=1, merges=0)
        self.assertEqual(v.commits, 1)

    def test_a_merge_commit_makes_t2(self):
        repo = self.repo()
        base = head_of(repo)
        git(repo, "checkout", "-q", "-b", "side")
        commit(repo, {"docs/x.md": "x\n"})
        git(repo, "checkout", "-q", "main")
        commit(repo, {"docs/y.md": "y\n"})
        git(repo, "merge", "-q", "--no-ff", "-m", "merge", "side")
        head = head_of(repo)
        self.assertEqual(commit_counts(repo, base, head), (3, 1))
        v = self.judged(repo, base, head)
        self.assertEqual((v.tier, v.reasons), (T2, ["T2 COMMITS: a merge commit inside the branch"]))

    def test_a_symlink_makes_t2(self):
        repo = self.repo()
        base = head_of(repo)
        os.symlink("docs/a.md", repo / "link")
        git(repo, "add", "link")
        git(repo, "commit", "-q", "-m", "link")
        head = head_of(repo)
        self.assertEqual(special_changes(repo, base, head), [Special("link", "symlink")])
        v = self.judged(repo, base, head)
        self.assertEqual(v.tier, T2)
        self.assertIn("T2 SPECIAL-SYMLINK: link", v.reasons)

    def test_a_mode_change_makes_t2(self):
        repo = self.repo()
        base = head_of(repo)
        git(repo, "update-index", "--chmod=+x", "build.sh")
        git(repo, "commit", "-q", "-m", "mode")
        head = head_of(repo)
        self.assertEqual(special_changes(repo, base, head), [Special("build.sh", "mode")])
        self.assertEqual(self.judged(repo, base, head).tier, T2)

    def test_a_submodule_makes_t2(self):
        repo = self.repo()
        base = head_of(repo)
        git(repo, "update-index", "--add", "--cacheinfo", f"160000,{base},sub")
        git(repo, "commit", "-q", "-m", "sub")
        head = head_of(repo)
        self.assertEqual(special_changes(repo, base, head), [Special("sub", "submodule")])
        self.assertEqual(self.judged(repo, base, head).tier, T2)

    def test_a_plain_edit_has_no_special_change(self):
        repo = self.repo()
        base = head_of(repo)
        head = commit(repo, {"docs/a.md": "2\n"})
        self.assertEqual(special_changes(repo, base, head), [])

    def test_a_rename_with_a_mode_change_is_found(self):
        repo = self.repo()
        base = head_of(repo)
        (repo / "moved").mkdir()
        git(repo, "mv", "build.sh", "moved/build.sh")
        git(repo, "update-index", "--chmod=+x", "moved/build.sh")
        git(repo, "commit", "-q", "-m", "move")
        self.assertEqual(special_changes(repo, base, head_of(repo)), [Special("moved/build.sh", "mode")])

    def test_a_pr_that_edits_the_config_is_judged_by_the_base_ref(self):
        repo = make_repo({".notchling/delivery.json": '{"tiers": {"t2": ["crates/app/**"]}}',
                          "crates/app/src/a.rs": "fn a() {}\n"})
        base = head_of(repo)
        git(repo, "checkout", "-q", "-b", "pr")
        head = commit(repo, {".notchling/delivery.json": "{}", "crates/app/src/a.rs": "fn a() { 1; }\n"})
        rules = load_rules(repo, "main")
        v = assess(repo, base, head, rules)
        self.assertEqual(v.tier, T2)
        self.assertIn("T2 FLOOR: .notchling/delivery.json", v.reasons)
        self.assertIn("T2 T2-PATH: crates/app/src/a.rs", v.reasons)
        self.assertEqual(v.rules_source, "main")
        lenient = load_rules(repo, "pr")
        self.assertEqual(assess(repo, base, head, lenient).tier, T2)

    def test_guard_reasons_reach_the_verdict(self):
        repo = make_repo({"crates/engine/src/contract/gaps.json": json.dumps({"entries": ["a"]})})
        base = head_of(repo)
        head = commit(repo, {"crates/engine/src/contract/gaps.json": json.dumps({"entries": ["a", "b"]})})
        v = self.judged(repo, base, head)
        self.assertEqual(v.tier, T2)
        self.assertTrue(any("GUARD-PROVIDER-GAPS" in r for r in v.reasons), v.reasons)

    def test_a_test_function_that_lost_its_assertions_is_found_in_the_blobs(self):
        repo = make_repo({"crates/engine/tests/chat.rs": RUST_BASE})
        base = head_of(repo)
        head = commit(repo, {"crates/engine/tests/chat.rs": RUST_HEAD})
        v = self.judged(repo, base, head)
        self.assertEqual(v.tier, T2)
        self.assertIn("test fn loses has no assertion left", v.reasons[0])

    def test_a_test_edit_that_keeps_every_assertion_is_t1(self):
        repo = make_repo({"crates/engine/tests/chat.rs": RUST_BASE})
        base = head_of(repo)
        head = commit(repo, {"crates/engine/tests/chat.rs": RUST_BASE.replace("(2, 2)", "(2, 3)")})
        self.assertEqual(self.judged(repo, base, head).tier, T1)

    def test_changes_given_by_the_caller_are_used(self):
        repo = self.repo()
        base = head_of(repo)
        head = commit(repo, {"docs/a.md": "2\n"})
        v = assess(repo, base, head, default_rules(), changes=[chg("crates/app/src/a.rs", added=["x"])])
        self.assertEqual(v.tier, T1)


class BinaryOrderTests(unittest.TestCase):
    def test_a_non_asset_binary_in_a_t0_path_is_t2(self):
        for path in ["docs/payload.bin", "crates/engine/tests/blob.bin"]:
            v = classify([Change(path, "A", None, (), (), True)], default_rules())
            self.assertEqual(v.tier, "T2", path)
            self.assertIn("BINARY", v.reasons[0])

    def test_an_asset_binary_in_docs_stays_t0(self):
        v = classify([Change("docs/a.png", "A", None, (), (), True)], default_rules())
        self.assertEqual(v.tier, "T0")


if __name__ == "__main__":
    unittest.main()

