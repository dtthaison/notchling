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
fn a_regular_file_is_read_whole() {
    let root = scratch("hits-regular");
    put(&root, "a.txt", "one\ntwo\n");
    assert_eq!(
        read_regular(&root.join("a.txt")).as_deref(),
        Some("one\ntwo\n")
    );
    assert_eq!(read_regular(&root.join("missing.txt")), None);
    assert_eq!(read_regular(&root), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_file_over_the_cap_or_with_a_nul_or_bad_utf8_is_not_read() {
    let root = scratch("hits-unreadable");
    put(&root, "big.txt", &"x".repeat(MAX_FILE_BYTES as usize + 1));
    put(&root, "edge.txt", &"x".repeat(MAX_FILE_BYTES as usize));
    std::fs::write(root.join("nul.txt"), b"a\0b").unwrap();
    std::fs::write(root.join("bad.txt"), b"a\xff\xfeb").unwrap();
    assert_eq!(read_regular(&root.join("big.txt")), None);
    assert_eq!(
        read_regular(&root.join("edge.txt")).map(|t| t.len() as u64),
        Some(MAX_FILE_BYTES)
    );
    assert_eq!(read_regular(&root.join("nul.txt")), None);
    assert_eq!(read_regular(&root.join("bad.txt")), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_symlink_is_not_read() {
    let root = scratch("hits-symlink");
    put(&root, "real.txt", "secret\n");
    std::os::unix::fs::symlink(root.join("real.txt"), root.join("link.txt")).unwrap();
    assert_eq!(read_regular(&root.join("link.txt")), None);
    assert!(read_regular(&root.join("real.txt")).is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_snippet_is_never_read_through_a_symlink() {
    let root = scratch("hits-inline-symlink");
    let outside = scratch("hits-outside");
    twenty_lines(&outside);
    std::os::unix::fs::symlink(outside.join("src/a.rs"), root.join("link.rs")).unwrap();
    let hits = vec![Hit {
        path: "link.rs".into(),
        line: 10,
        text: "line10".into(),
    }];
    assert_eq!(inline(&root, &hits, 4096), "");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn a_snippet_skips_a_file_that_is_too_big_or_binary() {
    let root = scratch("hits-inline-skip");
    put(
        &root,
        "big.rs",
        &"line\n".repeat(MAX_FILE_BYTES as usize / 4),
    );
    std::fs::write(root.join("bin.rs"), b"line\0\nline\n").unwrap();
    let hits: Vec<Hit> = ["big.rs", "bin.rs"]
        .iter()
        .map(|p| Hit {
            path: (*p).into(),
            line: 1,
            text: "line".into(),
        })
        .collect();
    assert_eq!(inline(&root, &hits, 4096), "");
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_symlinked_folder_is_not_walked() {
    let root = scratch("hits-walk-symlink");
    let outside = scratch("hits-walk-outside");
    put(&outside, "x.rs", "retry_count\n");
    put(&root, "src/a.rs", "retry_count\n");
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    std::os::unix::fs::symlink(outside.join("x.rs"), root.join("src/link.rs")).unwrap();
    let hits = search(&root, &words(&["retry_count"]));
    assert_eq!(
        hits.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(),
        ["src/a.rs"]
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn the_walk_stops_after_so_many_folders() {
    let root = scratch("hits-dirs");
    put(&root, "a0000/f.txt", "retry_count\n");
    for n in 1..=MAX_DIRS + 50 {
        std::fs::create_dir_all(root.join(format!("a{n:05}"))).unwrap();
    }
    put(&root, "zz/f.txt", "retry_count\n");
    let hits = search(&root, &words(&["retry_count"]));
    let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, ["a0000/f.txt"]);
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
