#![cfg(unix)]
use super::edit::Edit;
use super::edit_match::{apply, closest, Found};
use super::read::Read;
use super::{Tool, ToolContext, ToolOutput};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn replaced(f: Found) -> (String, usize, &'static str) {
    match f {
        Found::Replaced { text, count, tier } => (text, count, tier),
        other => panic!("{other:?}"),
    }
}

#[test]
fn exact_match_is_the_first_tier() {
    let (t, n, tier) = replaced(apply("a\nfoo(1)\nb\n", "foo(1)", "bar(2)", false));
    assert_eq!((t.as_str(), n, tier), ("a\nbar(2)\nb\n", 1, "exact"));
}

#[test]
fn two_exact_matches_need_replace_all() {
    assert_eq!(apply("x\nx\n", "x", "y", false), Found::Many(2));
    let (t, n, _) = replaced(apply("x\nx\n", "x", "y", true));
    assert_eq!((t.as_str(), n), ("y\ny\n", 2));
}

#[test]
fn curly_quotes_and_dashes_match_straight_ones() {
    let view = "say \u{201C}hi\u{201D} \u{2014} it\u{2019}s fine\nnext\n";
    let (t, n, tier) = replaced(apply(view, "say \"hi\" - it's fine", "say bye", false));
    assert_eq!(tier, "normalized quotes and dashes");
    assert_eq!((t.as_str(), n), ("say bye\nnext\n", 1));
}

#[test]
fn trailing_and_inner_spaces_are_forgiven_by_line() {
    let view = "fn a() {   \n    let  x = 1;\t\n}\n";
    let (t, _, tier) = replaced(apply(
        view,
        "fn a() {\n    let x = 1;\n}",
        "fn b() {}",
        false,
    ));
    assert_eq!(tier, "whitespace-normalized lines");
    assert_eq!(t, "fn b() {}\n");
}

#[test]
fn a_different_indentation_matches_and_the_new_text_follows_the_file() {
    let view = "impl A {\n        fn f() {\n            one();\n        }\n}\n";
    let old = "fn f() {\n    one();\n}";
    let new = "fn f() {\n    two();\n    three();\n}";
    let (t, _, tier) = replaced(apply(view, old, new, false));
    assert_eq!(tier, "indentation-flexible lines");
    assert_eq!(
        t,
        "impl A {\n        fn f() {\n            two();\n            three();\n        }\n}\n"
    );
}

#[test]
fn a_fallback_tier_that_finds_two_places_refuses_unless_replace_all() {
    let view = "let a = 1;\nmid\nlet a = 1;\n";
    assert_eq!(
        apply(view, "let  a = 1;", "let b = 2;", false),
        Found::Many(2)
    );
    let (t, n, tier) = replaced(apply(view, "let  a = 1;", "let b = 2;", true));
    assert_eq!((t.as_str(), n), ("let b = 2;\nmid\nlet b = 2;\n", 2));
    assert_eq!(tier, "whitespace-normalized lines");
}

#[test]
fn deleting_whole_lines_removes_them() {
    let (t, _, _) = replaced(apply("a\n  b  \nc\n", "b\n", "", false));
    assert_eq!(t, "a\nc\n");
}

#[test]
fn a_miss_is_a_miss() {
    assert_eq!(apply("alpha\nbeta\n", "gamma", "x", false), Found::Miss);
}

#[test]
fn the_closest_lines_are_numbered_like_read() {
    let view = "one\nfn compute_total(items: &[Item]) -> u64 {\n    items.len()\n}\nlast\n";
    let hint = closest(
        view,
        "fn compute_totals(items: &[Item]) -> u64 {\n    items.len()",
    )
    .unwrap();
    assert_eq!(
        hint,
        "     2\tfn compute_total(items: &[Item]) -> u64 {\n     3\t    items.len()"
    );
    assert!(closest(view, "zzzzzz qqqq xxxx").is_none());
}

fn setup() -> (tempfile::TempDir, ToolContext) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolContext::new(
        dir.path().canonicalize().unwrap(),
        Arc::new(AtomicBool::new(false)),
    );
    (dir, ctx)
}

fn edit(c: &ToolContext, old: &str, new: &str, all: bool) -> ToolOutput {
    Edit.run(
        &json!({"file_path": "f.txt", "old_string": old, "new_string": new, "replace_all": all}),
        c,
    )
}

fn read(c: &ToolContext) {
    Read.run(&json!({"file_path": "f.txt"}), c);
}

#[test]
fn edit_needs_a_read_and_refuses_a_changed_file() {
    let (_d, c) = setup();
    let file = c.cwd.join("f.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let first = edit(&c, "hello", "bye", false);
    assert!(first.is_error && first.content.contains("Read it first"));
    read(&c);
    std::fs::write(&file, "hello there\n").unwrap();
    assert!(edit(&c, "hello", "bye", false)
        .content
        .contains("changed since"));
    read(&c);
    let ok = edit(&c, "hello", "bye", false);
    assert!(!ok.is_error, "{}", ok.content);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "bye there\n");
    assert!(!edit(&c, "bye", "ciao", false).is_error);
}

#[test]
fn edit_keeps_crlf_line_endings() {
    let (_d, c) = setup();
    let file = c.cwd.join("f.txt");
    std::fs::write(&file, "a\r\nb\r\nc\r\n").unwrap();
    read(&c);
    let out = edit(&c, "a\nb", "x\ny\nz", false);
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "x\r\ny\r\nz\r\nc\r\n"
    );
}

#[test]
fn edit_miss_hints_closest_lines_and_an_already_applied_edit() {
    let (_d, c) = setup();
    let file = c.cwd.join("f.txt");
    std::fs::write(&file, "keep\nlet value = compute(a, b);\nend\n").unwrap();
    read(&c);
    let miss = edit(
        &c,
        "let value = compute(a, c);",
        "let value = other();",
        false,
    );
    assert!(miss.is_error);
    assert!(miss.content.contains("wasn't found"));
    assert!(miss.content.contains("     2\tlet value = compute(a, b);"));
    let applied = edit(
        &c,
        "let valu = compute(a, b);",
        "let value = compute(a, b);",
        false,
    );
    assert!(applied.content.contains("may already be applied"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "keep\nlet value = compute(a, b);\nend\n"
    );
}

#[test]
fn edit_checks_its_inputs() {
    let (_d, c) = setup();
    std::fs::write(c.cwd.join("f.txt"), "x\nx\n").unwrap();
    read(&c);
    assert!(edit(&c, "", "y", false).content.contains("Write"));
    assert!(edit(&c, "x", "x", false).content.contains("the same"));
    let many = edit(&c, "x", "y", false);
    assert!(many.is_error && many.content.contains("2 places"));
    let all = edit(&c, "x", "y", true);
    assert!(!all.is_error && all.content.contains("2 places changed"));
    assert!(Edit.run(&json!({"file_path": "f.txt"}), &c).is_error);
    assert!(Edit
        .run(
            &json!({"file_path": "../../etc/hosts", "old_string": "a", "new_string": "b", "replace_all": false}),
            &ToolContext {
                roots: vec![c.cwd.clone()],
                ..ToolContext::new(c.cwd.clone(), c.cancel.clone())
            }
        )
        .content
        .contains("outside"));
}

#[test]
fn a_tier_other_than_exact_is_named_in_the_result() {
    let (_d, c) = setup();
    std::fs::write(c.cwd.join("f.txt"), "    call();\n").unwrap();
    read(&c);
    let out = edit(&c, "call();", "call2();", false);
    assert!(!out.is_error);
    let out = edit(&c, "call2( );", "x", false);
    assert!(out.is_error);
    std::fs::write(c.cwd.join("f.txt"), "  \u{2018}q\u{2019}\n").unwrap();
    read(&c);
    let out = edit(&c, "'q'", "z", false);
    assert!(out
        .content
        .contains("Matched with normalized quotes and dashes"));
}
