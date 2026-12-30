use super::review::{
    prompt_in_part, prompt_ruled, prompt_with, report, Finding, Findings, Meta, PartOf,
    ReportInput, Severity, Verdict, MAX_FINDINGS,
};
use super::review_parts::*;
use super::review_post::{diff_map, memo, plan, PlanMeta, ReviewPlan};
use crate::delivery::tier::listed_generated;

fn meta() -> Meta<'static> {
    Meta {
        repo: "octo/hello",
        number: 7,
        head_sha: "abc",
        base_ref: "main",
        title: "T",
        body: "B",
    }
}

fn token_of(text: &str) -> String {
    let after = text.split("BEGIN DIFF ").last().unwrap();
    after.lines().next().unwrap().to_string()
}

#[test]
fn a_prompt_with_no_part_is_todays_prompt() {
    let plain = prompt_ruled(&meta(), "d", Some("rules")).unwrap();
    let same = prompt_in_part(&meta(), "d", Some("rules"), None).unwrap();
    assert_eq!(
        plain.replace(&token_of(&plain), "T"),
        same.replace(&token_of(&same), "T")
    );
}

#[test]
fn a_part_prompt_says_which_part_and_names_the_other_files_as_data() {
    let part = PartOf {
        number: 2,
        of: 5,
        others: vec!["src/x.rs".into(), "src/y.rs".into()],
    };
    let text = prompt_in_part(&meta(), "d", None, Some(&part)).unwrap();
    let token = token_of(&text);
    assert!(text.starts_with(&prompt_with(&token, &meta(), "B", "d")));
    assert!(text.contains("part 2 of 5"));
    assert!(text.contains(&format!(
        "BEGIN OTHER FILES {token}\nsrc/x.rs\nsrc/y.rs\nEND OTHER FILES {token}\n"
    )));
}

fn planned(left_out: &[String], cut: bool) -> ReviewPlan {
    let old = found(
        Verdict::Changes,
        vec![finding("src/b.rs", Severity::High, "old claim")],
    );
    let before = memo("older", &old, &diff_map(&file("src/b.rs", 3)));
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
            unread: false,
        },
        &found(Verdict::Merge, Vec::new()),
        &diff_map(&file("src/a.rs", 1)),
        Some(&before),
    )
}

#[test]
fn the_posted_review_says_what_was_left_out_and_claims_no_fix_there() {
    let whole = planned(&[], false);
    assert_eq!(whole.fixed, 1);
    assert!(!whole.body.contains("Not reviewed"));
    let part = planned(&["src/b.rs".to_string()], false);
    assert_eq!(part.fixed, 0);
    assert!(part.body.contains("\nNot reviewed in full: `src/b.rs`.\n"));
    assert!(part.flat.contains("Not reviewed in full: `src/b.rs`."));
}

#[test]
fn a_cut_diff_claims_no_fix_in_a_file_it_does_not_show() {
    let cut = planned(&[], true);
    assert_eq!(cut.fixed, 0);
    assert!(cut.body.contains("the diff was cut"));
}

#[test]
fn a_long_left_out_list_is_counted_past_the_first_files() {
    let names: Vec<String> = (0..9).map(|n| format!("f{n}")).collect();
    let body = planned(&names, false).body;
    assert!(body.contains("`f4` and 4 more."));
    assert!(!body.contains("`f5`"));
}

pub(super) fn hunk(at: usize, lines: usize, tag: &str) -> String {
    let mut out = format!("@@ -{at},0 +{at},{lines} @@\n");
    for n in 0..lines {
        out.push_str(&format!("+{tag} {n}\n"));
    }
    out
}

pub(super) fn head(path: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n")
}

pub(super) fn file(path: &str, lines: usize) -> String {
    head(path) + &hunk(1, lines, path)
}

pub(super) fn none(_: &str) -> bool {
    false
}

pub(super) fn files(split: &Split) -> Vec<Vec<&str>> {
    split
        .parts
        .iter()
        .map(|p| p.files.iter().map(String::as_str).collect())
        .collect()
}

pub(super) fn left(split: &Split) -> Vec<(&str, &str)> {
    split
        .left_out
        .iter()
        .map(|l| (l.file.as_str(), l.reason.code()))
        .collect()
}

#[test]
fn lock_files_binaries_and_pure_renames_are_left_out_and_named() {
    let diff = [
        file("src/a.rs", 3),
        file("Cargo.lock", 900),
        "diff --git a/art/x.png b/art/x.png\nindex 1..2 100644\nBinary files a/art/x.png and b/art/x.png differ\n".to_string(),
        "diff --git a/src/old.rs b/src/new.rs\nsimilarity index 100%\nrename from src/old.rs\nrename to src/new.rs\n".to_string(),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/a.rs"]]);
    assert_eq!(
        left(&split),
        vec![
            ("Cargo.lock", "lock_file"),
            ("art/x.png", "binary"),
            ("src/new.rs", "rename")
        ]
    );
    assert_eq!(split.parts[0].diff, file("src/a.rs", 3));
    assert!(!split.unread());
}

#[test]
fn a_rename_with_changes_is_reviewed() {
    let diff = "diff --git a/src/old.rs b/src/new.rs\nsimilarity index 90%\nrename from src/old.rs\nrename to src/new.rs\n--- a/src/old.rs\n+++ b/src/new.rs\n@@ -1 +1 @@\n-a\n+b\n";
    let split = split(diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/new.rs"]]);
    assert!(split.left_out.is_empty());
}

#[test]
fn a_deleted_file_is_named_by_its_old_path() {
    let diff = "diff --git a/src/gone.rs b/src/gone.rs\ndeleted file mode 100644\n--- a/src/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n";
    assert_eq!(files(&split(diff, false, &none)), vec![vec!["src/gone.rs"]]);
}

#[test]
fn only_what_the_projects_delivery_file_lists_is_generated() {
    let listed = listed_generated(Some(
        r#"{"version":1,"approvers":["a"],"tiers":{"generated":["gen/**","!gen/keep.rs"]}}"#,
    ));
    let diff = [
        file("gen/a.rs", 900),
        file("gen/keep.rs", 1),
        file("docs/x.md", 1),
    ]
    .concat();
    let split = split(&diff, false, &|path| listed.has(path));
    assert_eq!(
        files(&split),
        vec![vec!["gen/keep.rs", "docs/x.md"], vec!["gen/a.rs"]]
    );
    assert!(split.left_out.is_empty());
    assert!(!listed_generated(None).has("Cargo.lock"));
    assert!(!listed_generated(Some("not json")).has("gen/a.rs"));
}

#[test]
fn files_pack_in_order_into_parts_of_at_most_800_lines() {
    let diff = [
        file("a/1.rs", 500),
        file("b/2.rs", 500),
        file("c/3.rs", 300),
        file("d/4.rs", 300),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(
        files(&split),
        vec![vec!["a/1.rs", "c/3.rs"], vec!["b/2.rs", "d/4.rs"]]
    );
    assert_eq!(split.others(0), vec!["b/2.rs", "d/4.rs"]);
}

#[test]
fn files_of_one_folder_stay_together_when_that_is_free() {
    let diff = [
        file("a/1.rs", 500),
        file("b/2.rs", 500),
        file("b/3.rs", 100),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(
        files(&split),
        vec![vec!["a/1.rs"], vec!["b/2.rs", "b/3.rs"]]
    );
}

#[test]
fn a_file_over_800_lines_is_cut_at_hunk_borders() {
    let diff = head("src/big.rs")
        + &hunk(1, 500, "one")
        + &hunk(1000, 500, "two")
        + &hunk(2000, 200, "three");
    let split = split(&diff, false, &none);
    assert_eq!(files(&split), vec![vec!["src/big.rs"], vec!["src/big.rs"]]);
    assert_eq!(
        split.parts[0].diff,
        head("src/big.rs") + &hunk(1, 500, "one")
    );
    assert_eq!(
        split.parts[1].diff,
        head("src/big.rs") + &hunk(1000, 500, "two") + &hunk(2000, 200, "three")
    );
    assert!(split.others(0).is_empty());
    assert!(split.left_out.is_empty());
}

#[test]
fn one_hunk_over_800_goes_alone_and_over_2000_is_left_out() {
    let diff = [
        file("src/a.rs", 10),
        file("src/huge.rs", 2000),
        file("src/b.rs", 10),
        file("src/past.rs", 2001),
    ]
    .concat();
    let split = split(&diff, false, &none);
    assert_eq!(
        files(&split),
        vec![vec!["src/a.rs", "src/b.rs"], vec!["src/huge.rs"]]
    );
    assert_eq!(left(&split), vec![("src/past.rs", "too_large")]);
    assert!(split.unread());
}

#[test]
fn past_eight_parts_docs_then_tests_go_first_and_are_named() {
    let mut diff = file("docs/a.md", 700) + &file("crates/x/tests/t.rs", 700);
    for n in 0..8 {
        diff += &file(&format!("src/f{n}.rs"), 700);
    }
    let split = split(&diff, false, &none);
    assert_eq!(split.parts.len(), MAX_PARTS);
    assert_eq!(split.parts[0].files, vec!["src/f0.rs"]);
    assert_eq!(
        left(&split),
        vec![("crates/x/tests/t.rs", "no_room"), ("docs/a.md", "no_room")]
    );
}

#[test]
fn a_cut_diff_keeps_the_whole_files_and_names_the_cut_one() {
    let diff = file("src/a.rs", 3) + &head("src/b.rs") + "@@ -1,0 +1,9 @@\n+hal";
    let split = split(&diff, true, &none);
    assert_eq!(files(&split), vec![vec!["src/a.rs"]]);
    assert_eq!(left(&split), vec![("src/b.rs", "cut")]);
    assert!(split.unread());
}

pub(super) fn finding(file: &str, severity: Severity, claim: &str) -> Finding {
    Finding {
        file: file.into(),
        line: 1,
        claim: claim.into(),
        evidence: "+x".into(),
        severity,
    }
}

pub(super) fn found(verdict: Verdict, findings: Vec<Finding>) -> Findings {
    Findings { verdict, findings }
}

#[test]
fn joined_findings_drop_doubles_and_other_parts_files_and_sort_worst_first() {
    let diff = file("a/1.rs", 500) + &file("b/2.rs", 500);
    let split = split(&diff, false, &none);
    let first = found(
        Verdict::Changes,
        vec![
            finding("a/1.rs", Severity::Low, "low"),
            finding("a/1.rs", Severity::Low, "low"),
            finding("b/2.rs", Severity::High, "not mine"),
        ],
    );
    let second = found(
        Verdict::NotRight,
        vec![finding("b/b/2.rs", Severity::High, "high")],
    );
    let third = found(Verdict::Merge, Vec::new());
    let joined = join(&[
        (&split.parts[0], &first),
        (&split.parts[1], &second),
        (&split.parts[1], &third),
    ]);
    assert_eq!(joined.verdict, Verdict::NotRight);
    assert_eq!(
        joined.findings,
        vec![
            finding("b/2.rs", Severity::High, "high"),
            finding("a/1.rs", Severity::Low, "low")
        ]
    );
}

#[test]
fn joined_findings_stop_at_the_limit_and_keep_the_worst() {
    let diff = file("a/1.rs", 500) + &file("b/2.rs", 500);
    let split = split(&diff, false, &none);
    let lows: Vec<Finding> = (0..MAX_FINDINGS)
        .map(|n| finding("a/1.rs", Severity::Low, &format!("c{n}")))
        .collect();
    let first = found(Verdict::Merge, lows);
    let second = found(
        Verdict::Changes,
        vec![finding("b/2.rs", Severity::Medium, "m")],
    );
    let joined = join(&[(&split.parts[0], &first), (&split.parts[1], &second)]);
    assert_eq!(joined.verdict, Verdict::Changes);
    assert_eq!(joined.findings.len(), MAX_FINDINGS);
    assert_eq!(joined.findings[0].severity, Severity::Medium);
}

#[test]
fn a_report_in_parts_only_adds_fields() {
    let input = ReportInput {
        repo: "octo/hello",
        number: 7,
        head_sha: "abc",
        model: "m1",
        truncated: false,
    };
    let findings = found(Verdict::Merge, Vec::new());
    let left = vec![LeftOut {
        file: "Cargo.lock".into(),
        reason: LeftReason::Lockfile,
    }];
    let plain: serde_json::Value = serde_json::from_slice(&report(&input, &findings)).unwrap();
    let mut value: serde_json::Value =
        serde_json::from_slice(&report_in_parts(&input, &findings, 5, &left)).unwrap();
    assert_eq!(value["parts"], 5);
    assert_eq!(value["leftOut"][0]["file"], "Cargo.lock");
    assert_eq!(value["leftOut"][0]["reason"], "lock_file");
    assert_eq!(left_files(&value), vec!["Cargo.lock"]);
    let map = value.as_object_mut().unwrap();
    map.remove("parts");
    map.remove("leftOut");
    assert_eq!(value, plain);
}
