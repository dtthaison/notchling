use super::review::{changed_lines, Findings, Severity, Verdict};
use super::review_parts::*;
use super::review_parts_tests::{file, files, finding, found, head, hunk, left, none};
use super::review_post::{diff_map, plan, PlanMeta};
use crate::github::MAX_DIFF;

fn binary(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\nindex 1..2 100644\nBinary files a/{path} and b/{path} differ\n")
}

#[test]
fn a_binary_named_like_a_real_file_cannot_hide_it() {
    let diff = [binary("a b/big.rs"), file("big.rs", 2500), file("ok.rs", 3)].concat();
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["ok.rs"]]);
    assert_eq!(
        left(&split),
        vec![("a b/big.rs", "binary"), ("big.rs", "too_large")]
    );
    assert!(split.unread());
}

#[test]
fn a_header_is_cut_into_its_two_equal_halves() {
    let diff = concat!(
        "diff --git a/a b/t.sh b/a b/t.sh\nold mode 100644\nnew mode 100755\n",
        "diff --git \"a/x b/y\\303\\257.sh\" \"b/x b/y\\303\\257.sh\"\nold mode 100644\nnew mode 100755\n",
    );
    let split = split(diff, false, &none);
    assert_eq!(files(&split), vec![vec!["a b/t.sh", "x b/y\\303\\257.sh"]]);
}

#[test]
fn an_unread_reason_replaces_a_read_one_and_never_the_other_way() {
    let mut split = Split::default();
    split.leave("a.rs", LeftReason::Rename);
    assert!(!split.unread());
    split.leave("a.rs", LeftReason::NoRoom);
    split.leave("a.rs", LeftReason::Lockfile);
    assert_eq!(left(&split), vec![("a.rs", "no_room")]);
    assert!(split.unread());
}

#[test]
fn only_an_exact_lock_name_is_skipped() {
    let diff = [
        file("src/payload.lock", 900),
        file("Cargo.lock", 900),
        file("web/Yarn.lock", 1),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/payload.lock"]]);
    assert_eq!(
        left(&split),
        vec![("Cargo.lock", "lock_file"), ("web/Yarn.lock", "lock_file")]
    );
    assert!(!split.unread());
}

fn listed(path: &str) -> bool {
    path.contains("fixtures/")
}

#[test]
fn a_generated_file_is_read_when_there_is_room() {
    let diff = [
        file("crates/app/src/fixtures/evil.rs", 3),
        file("docs/a.md", 700),
        file("src/a.rs", 700),
    ]
    .concat();
    let split = split(&diff, false, &listed);
    assert_eq!(
        files(&split),
        vec![
            vec!["src/a.rs", "crates/app/src/fixtures/evil.rs"],
            vec!["docs/a.md"]
        ]
    );
    assert!(split.left_out.is_empty());
}

#[test]
fn generated_files_come_after_docs_and_those_with_no_room_are_unread() {
    let mut diff = file("x/fixtures/gen.rs", 700) + &file("docs/a.md", 700);
    for n in 0..7 {
        diff += &file(&format!("src/f{n}.rs"), 700);
    }
    let split = split(&diff, false, &listed);
    assert_eq!(split.parts[MAX_PARTS - 1].files, vec!["docs/a.md"]);
    assert_eq!(left(&split), vec![("x/fixtures/gen.rs", "generated")]);
    assert!(split.unread());
}

#[test]
fn a_generated_hunk_too_long_to_read_is_unread_and_named_as_generated() {
    let diff = file("x/fixtures/gen.rs", 2500) + &file("src/a.rs", 3);
    let split = split(&diff, false, &listed);
    assert_eq!(files(&split), vec![vec!["src/a.rs"]]);
    assert_eq!(left(&split), vec![("x/fixtures/gen.rs", "generated")]);
    assert!(split.unread());
}

#[test]
fn a_binary_counts_as_read_only_with_a_known_asset_ending() {
    let assets = [
        "png", "jpg", "jpeg", "gif", "webp", "ico", "icns", "pdf", "woff", "woff2", "ttf", "otf",
        "mp3", "wav", "mp4", "mov", "PNG",
    ];
    for ending in assets {
        let split = split(&binary(&format!("art/x.{ending}")), false, &none);
        assert_eq!(split.left_out.len(), 1, "{ending}");
        assert!(!split.unread(), "{ending}");
    }
    for name in ["web/x.js", "tool", "bin/png", "a.bin", "x.svg", "x.png.js"] {
        let split = split(&binary(name), false, &none);
        assert_eq!(left(&split), vec![(name, "binary")]);
        assert!(split.unread(), "{name}");
    }
}

#[test]
fn a_binary_that_was_something_else_before_is_unread() {
    let diff = "diff --git a/x.js b/x.png\nsimilarity index 50%\nrename from x.js\nrename to x.png\nBinary files a/x.js and b/x.png differ\n";
    assert!(split(diff, false, &none).unread());
}

fn posted(found: &Findings, left_out: &[String], cut: bool, unread: bool) -> String {
    plan(
        &PlanMeta {
            number: 7,
            head_sha: "abcdef0123",
            model: "m1",
            login: "bot",
            rules_missing: None,
            rules_unreadable: None,
            left_out,
            cut,
            unread,
        },
        found,
        &diff_map(&file("src/a.rs", 1)),
        None,
    )
    .body
}

#[test]
fn a_review_that_left_code_unread_never_says_looks_good() {
    let clean = found(Verdict::Merge, Vec::new());
    let left = ["src/b.rs".to_string()];
    let whole = "Looks good.\n";
    let part = "Reviewed in part: no problems in what was read.\n";
    assert!(posted(&clean, &[], false, false).starts_with(whole));
    assert!(posted(&clean, &left, false, false).starts_with(whole));
    assert!(posted(&clean, &left, false, true).starts_with(part));
    assert!(posted(&clean, &left, true, false).starts_with(part));
    let some = found(
        Verdict::Changes,
        vec![finding("src/a.rs", Severity::Low, "c")],
    );
    assert!(posted(&some, &left, false, true).starts_with("Has findings.\n"));
}

#[test]
fn a_report_says_when_code_was_left_unread() {
    let input = super::review::ReportInput {
        repo: "octo/hello",
        number: 7,
        head_sha: "abc",
        model: "m1",
        truncated: false,
    };
    let merge = found(Verdict::Merge, Vec::new());
    let value = |reason| -> serde_json::Value {
        let left = [LeftOut {
            file: "a".into(),
            reason,
        }];
        serde_json::from_slice(&report_in_parts(&input, &merge, 1, &left)).unwrap()
    };
    assert_eq!(value(LeftReason::NoRoom)["unread"], true);
    assert_eq!(value(LeftReason::Lockfile).get("unread"), None);
}

#[test]
fn a_finding_filed_under_a_name_no_part_knows_is_kept() {
    let diff = concat!(
        "diff --git a/src/old.rs b/src/new.rs\nsimilarity index 90%\nrename from src/old.rs\nrename to src/new.rs\n",
        "--- a/src/old.rs\n+++ b/src/new.rs\n@@ -1 +1 @@\n-a\n+b\n",
        "diff --git \"a/src/na\\303\\257ve.rs\" \"b/src/na\\303\\257ve.rs\"\n",
        "--- \"a/src/na\\303\\257ve.rs\"\n+++ \"b/src/na\\303\\257ve.rs\"\n@@ -1 +1 @@\n-a\n+b\n",
    );
    let split = split(diff, false, &none);
    let answer = found(
        Verdict::Changes,
        vec![
            finding("src/old.rs", Severity::High, "old name"),
            finding("src/na\u{ef}ve.rs", Severity::High, "read name"),
        ],
    );
    let joined = join(&[(&split.parts[0], &answer)]);
    assert_eq!(joined, answer);
}

fn wide(path: &str, bytes: usize) -> String {
    head(path) + &format!("@@ -1,0 +1,1 @@\n+{}\n", "x".repeat(bytes))
}

#[test]
fn a_part_holds_at_most_the_diff_byte_limit() {
    let diff = [
        wide("a/1.rs", 90_000),
        wide("a/2.rs", 90_000),
        wide("a/3.rs", 90_000),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(
        files(&split),
        vec![vec!["a/1.rs", "a/2.rs"], vec!["a/3.rs"]]
    );
    assert!(split.parts.iter().all(|p| p.diff.len() <= MAX_DIFF));
}

#[test]
fn a_file_over_the_byte_limit_is_cut_at_hunk_borders() {
    let long = |at: usize| format!("@@ -{at},0 +{at},1 @@\n+{}\n", "x".repeat(120_000));
    let diff = head("src/big.rs") + &long(1) + &long(1000);
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/big.rs"], vec!["src/big.rs"]]);
    assert_eq!(split.parts[0].diff, head("src/big.rs") + &long(1));
    assert!(split.left_out.is_empty());
}

#[test]
fn a_hunk_over_the_byte_limit_is_left_out_as_too_large() {
    let diff = wide("web/min.js", 2_900_000) + &file("src/a.rs", 3);
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/a.rs"]]);
    assert_eq!(left(&split), vec![("web/min.js", "too_large")]);
    assert!(split.unread());
}

#[test]
fn a_part_never_passes_the_limit_by_its_heads_or_its_last_newline() {
    let room = MAX_DIFF - head("a.rs").len() - "@@ -1,0 +1,1 @@\n+\n".len();
    let fits = split(&wide("a.rs", room), false, &none);
    assert_eq!(fits.parts[0].diff.len(), MAX_DIFF);
    let over = split(&wide("a.rs", room + 1), false, &none);
    assert!(over.parts.is_empty());
    let bare = wide("a.rs", room);
    let end = split(bare.trim_end_matches('\n'), false, &none);
    assert_eq!(end.parts[0].diff.len(), MAX_DIFF);
}

#[test]
fn added_and_removed_lines_that_look_like_file_headers_are_counted() {
    let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n+++i;\n+++ spaced\n--- gone\n---x\ndiff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n+one\n";
    assert_eq!(changed_lines(diff), 5);
}

#[test]
fn a_small_diff_keeps_the_count_it_had() {
    let diff = head("src/a.rs") + &hunk(1, 800, "x");
    assert_eq!(changed_lines(&diff), 800);
}

#[test]
fn a_part_that_asked_for_changes_never_loses_every_finding() {
    let diff = file("a/1.rs", 500) + &file("b/2.rs", 500);
    let split = split(&diff, false, &none);
    let first = found(Verdict::Merge, Vec::new());
    let named = || vec![finding("b/a/1.rs", Severity::High, "elsewhere")];
    for verdict in [Verdict::Changes, Verdict::NotRight] {
        let second = found(verdict, named());
        let joined = join(&[(&split.parts[0], &first), (&split.parts[1], &second)]);
        assert_eq!(joined.verdict, verdict);
        assert_eq!(
            joined.findings,
            vec![finding("a/1.rs", Severity::High, "elsewhere")]
        );
    }
    let merge = found(Verdict::Merge, named());
    let joined = join(&[(&split.parts[0], &first), (&split.parts[1], &merge)]);
    assert!(joined.findings.is_empty());
}

#[test]
fn changes_asked_for_with_no_place_never_read_as_good() {
    let asked = "Changes were asked for, without a named place.\n";
    let left = ["src/b.rs".to_string()];
    for verdict in [Verdict::Changes, Verdict::NotRight] {
        let empty = found(verdict, Vec::new());
        assert!(posted(&empty, &[], false, false).starts_with(asked));
        assert!(posted(&empty, &left, true, true).starts_with(asked));
    }
}
