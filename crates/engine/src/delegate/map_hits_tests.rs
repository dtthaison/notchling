use super::*;
use crate::delegate::test_support::scratch;

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn names_in_the_brief_are_found_in_every_form() {
    let found = identifiers(
        "Fix `retry_count` in DelegateOptions via notchling_engine::delegate::map and update options.rs, see `a b`. e.g. nothing 1.5 http://x.com/y.rs",
    );
    assert_eq!(
        found,
        words(&[
            "retry_count",
            "DelegateOptions",
            "notchling_engine::delegate::map",
            "options.rs"
        ])
    );
}

#[test]
fn plain_words_and_short_forms_are_not_names() {
    assert!(identifiers("make the notch bigger. it is 1.5 times, i.e. fine").is_empty());
    assert_eq!(
        identifiers("check `Cargo.toml` and src/lib.rs. then `foo()`"),
        words(&["Cargo.toml", "foo", "src/lib.rs"])
    );
}

#[test]
fn an_unclosed_backtick_is_plain_text() {
    assert_eq!(
        identifiers("look at `retry_count here"),
        words(&["retry_count"])
    );
}

#[test]
fn only_so_many_names_are_taken() {
    let brief: Vec<String> = (0..30).map(|n| format!("name_{n}")).collect();
    assert_eq!(identifiers(&brief.join(" ")).len(), MAX_IDENTS);
}

#[test]
fn the_walk_skips_what_it_must_and_sorts_by_file_then_line() {
    let root = scratch("hits-walk");
    put(&root, "src/b.rs", "x\nuse retry_count;\n");
    put(
        &root,
        "src/a.rs",
        "retry_count\nnothing\nfn retry_count() {}\n",
    );
    put(&root, "target/x.rs", "retry_count\n");
    put(&root, "node_modules/p/i.js", "retry_count\n");
    put(&root, "build/b.rs", "retry_count\n");
    put(&root, "dist/d.rs", "retry_count\n");
    put(&root, ".git/config", "retry_count\n");
    put(&root, ".claude/skills/s.md", "retry_count\n");
    put(&root, ".hidden/h.rs", "retry_count\n");
    put(&root, "docs/local/old.md", "retry_count\n");
    put(&root, "docs/notes.md", "retry_count in the notes\n");
    put(
        &root,
        "src/big.rs",
        &format!(
            "{}\nretry_count\n",
            "x".repeat(MAX_FILE_BYTES as usize + 10)
        ),
    );
    std::fs::write(root.join("src/bin.dat"), b"retry_count \xff\xfe\n").unwrap();
    let hits = search(&root, &words(&["retry_count"]));
    let got: Vec<(String, usize)> = hits.iter().map(|h| (h.path.clone(), h.line)).collect();
    assert_eq!(
        got,
        vec![
            ("docs/notes.md".to_string(), 1),
            ("src/a.rs".to_string(), 1),
            ("src/a.rs".to_string(), 3),
            ("src/b.rs".to_string(), 2),
        ]
    );
    assert_eq!(hits[2].text, "fn retry_count() {}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn one_name_gives_only_so_many_hits() {
    let root = scratch("hits-cap");
    put(&root, "a.txt", &"retry_count\n".repeat(50));
    let hits = search(&root, &words(&["retry_count"]));
    assert_eq!(hits.len(), PER_IDENT);
    assert_eq!(
        hits.iter().map(|h| h.line).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn all_hits_together_are_capped() {
    let root = scratch("hits-total");
    let names: Vec<String> = (0..12).map(|n| format!("name_{n:02}")).collect();
    for n in 0..12 {
        put(
            &root,
            &format!("f{n:02}.txt"),
            &format!("{}\n", names.join("\n")),
        );
    }
    let hits = search(&root, &names);
    assert_eq!(hits.len(), MAX_HITS);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_name_that_is_a_file_path_hits_the_file() {
    let root = scratch("hits-path");
    put(&root, "crates/engine/options.rs", "pub struct Thing;\n");
    put(
        &root,
        "crates/engine/other_options.rs",
        "pub struct Other;\n",
    );
    let hits = search(&root, &words(&["options.rs"]));
    assert_eq!(hits.len(), 1);
    assert_eq!(
        (hits[0].path.as_str(), hits[0].line),
        ("crates/engine/options.rs", 1)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn no_names_means_no_walk() {
    let root = scratch("hits-none");
    put(&root, "a.txt", "anything\n");
    assert!(search(&root, &[]).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_long_line_is_clipped() {
    let root = scratch("hits-clip");
    put(
        &root,
        "a.txt",
        &format!("retry_count {}\n", "y".repeat(500)),
    );
    let hits = search(&root, &words(&["retry_count"]));
    assert!(hits[0].text.ends_with("..."));
    assert_eq!(hits[0].text.chars().count(), LINE_CHARS + 3);
    let _ = std::fs::remove_dir_all(&root);
}

fn twenty_lines(root: &Path) {
    let text: String = (1..=20).map(|n| format!("line{n}\n")).collect();
    put(root, "src/a.rs", &text);
}

#[test]
fn a_snippet_holds_three_lines_before_and_six_after() {
    let root = scratch("hits-inline");
    twenty_lines(&root);
    let hits = search(&root, &words(&["line10"]));
    let text = inline(&root, &hits, 4096);
    assert!(text.contains("#### src/a.rs:7-16\n"), "{text}");
    assert!(text.contains("\n7: line7\n") && text.contains("\n16: line16\n"));
    assert!(!text.contains("\n6: line6\n") && !text.contains("\n17: line17\n"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn overlapping_snippets_are_not_repeated() {
    let root = scratch("hits-overlap");
    twenty_lines(&root);
    let hits = search(&root, &words(&["line10", "line12"]));
    assert_eq!(hits.len(), 2);
    let text = inline(&root, &hits, 4096);
    assert_eq!(text.matches("#### src/a.rs:").count(), 1, "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn snippets_stop_at_the_budget() {
    let root = scratch("hits-budget");
    twenty_lines(&root);
    let hits = search(&root, &words(&["line10"]));
    assert_eq!(inline(&root, &hits, 20), "");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn hits_print_as_path_line_text() {
    let hits = vec![Hit {
        path: "src/a.rs".into(),
        line: 3,
        text: "fn x() {}".into(),
    }];
    assert_eq!(render(&hits), "- src/a.rs:3: fn x() {}");
}
