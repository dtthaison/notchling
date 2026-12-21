use super::date::days_from_civil;
use super::wire::{closing_issues, default_branch, issue_created, pulls, runs};
use crate::github::Error;

fn at(month: u32, day: u32, hour: u64, minute: u64) -> u64 {
    let days = u64::try_from(days_from_civil(2026, month, day)).expect("after 1970");
    days * 86_400 + hour * 3600 + minute * 60
}

fn pull_json(number: u64, merged: &str, updated: &str, base: &str, body: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"T{number}","body":{body},"created_at":"2026-12-01T08:00:00Z","updated_at":"{updated}","merged_at":{merged},"base":{{"ref":"{base}"}}}}"#
    )
}

fn run_json(extra: &str) -> String {
    format!(
        r#"{{"id":7,"name":"rust","head_sha":"abc","head_branch":"main","event":"push","conclusion":"success","run_attempt":1,"created_at":"2026-12-01T08:00:00Z","run_started_at":"2026-12-01T08:00:05Z","updated_at":"2026-12-01T08:10:00Z"{extra}}}"#
    )
}

#[test]
fn closing_keywords_in_every_form() {
    for text in [
        "Fixes #7",
        "fixes #7",
        "FIXES #7",
        "fix #7",
        "Fixed #7",
        "closes #7",
        "Close #7",
        "closed #7",
        "Resolves #7",
        "resolve #7",
        "resolved #7",
        "Fixes: #7",
        "fixes   #7",
        "fixes\n#7",
    ] {
        assert_eq!(closing_issues("", text), vec![7], "{text}");
    }
}

#[test]
fn a_keyword_at_the_end_of_the_title_does_not_reach_into_the_body() {
    assert!(closing_issues("Add a fix", "#123 details").is_empty());
    assert_eq!(closing_issues("Fixes #4", "also closes #5"), vec![4, 5]);
}

#[test]
fn closing_issues_ignores_what_is_not_this_repository() {
    assert!(closing_issues("", "Resolves octo/other#9").is_empty());
    assert!(closing_issues("", "Fixes https://github.com/octo/hello/issues/9").is_empty());
    assert!(closing_issues("", "Fixes GH-9").is_empty());
    assert!(closing_issues("", "refixes #9 and prefixes #8").is_empty());
    assert!(closing_issues("", "see #9").is_empty());
    assert!(closing_issues("", "Fixes #0").is_empty());
    assert!(closing_issues("", "Fixes #7abc").is_empty());
}

#[test]
fn closing_issues_reads_the_title_and_the_body() {
    assert_eq!(closing_issues("Fixes #3", "and closes #1"), vec![1, 3]);
}

#[test]
fn closing_issues_are_sorted_deduplicated_and_capped() {
    assert_eq!(
        closing_issues("", "fixes #9\ncloses #2\nresolves #9\nfixes #5"),
        vec![2, 5, 9]
    );
    let many: String = (1..=30).map(|n| format!("fixes #{n}\n")).collect();
    let found = closing_issues("", &many);
    assert_eq!(found.len(), 20);
    assert_eq!(found.first(), Some(&1));
    assert_eq!(found.last(), Some(&20));
}

#[test]
fn closing_issues_survive_huge_numbers() {
    assert_eq!(
        closing_issues("", "fixes #99999999999999999999999 and fixes #4"),
        vec![4]
    );
}

#[test]
fn pulls_keep_merged_rows_and_count_all() {
    let text = format!(
        "[{},{},{}]",
        pull_json(
            3,
            r#""2026-12-03T10:00:00Z""#,
            "2026-12-03T10:00:00Z",
            "main",
            r#""Fixes #7""#
        ),
        pull_json(2, "null", "2026-12-02T09:00:00Z", "main", "null"),
        pull_json(
            1,
            r#""2026-12-01T12:00:00Z""#,
            "2026-12-01T12:00:00Z",
            "release",
            "null"
        ),
    );
    let page = pulls(&text).expect("pulls");
    assert_eq!(page.count, 3);
    assert_eq!(page.oldest_updated, Some(at(12, 1, 12, 0)));
    assert_eq!(page.merged.len(), 2);
    let (first, base) = &page.merged[0];
    assert_eq!(base, "main");
    assert_eq!(first.number, 3);
    assert_eq!(first.created, at(12, 1, 8, 0));
    assert_eq!(first.merged, at(12, 3, 10, 0));
    assert_eq!(first.closes, vec![7]);
    let (second, base) = &page.merged[1];
    assert_eq!(base, "release");
    assert_eq!(second.number, 1);
    assert!(second.closes.is_empty());
}

#[test]
fn pulls_of_an_empty_page() {
    let page = pulls("[]").expect("empty");
    assert_eq!(page.count, 0);
    assert_eq!(page.oldest_updated, None);
    assert!(page.merged.is_empty());
}

#[test]
fn pulls_reject_what_is_not_a_list_of_pulls() {
    assert!(pulls("{}").is_err());
    assert!(pulls("not json").is_err());
    assert!(pulls(r#"[{"number":1}]"#).is_err());
    let no_base = r#"[{"number":1,"created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:00:00Z","merged_at":"2026-12-01T08:00:00Z"}]"#;
    assert!(pulls(no_base).is_err());
}

#[test]
fn runs_parse_with_defaults_and_skip_broken_rows() {
    let minimal = r#"{"id":9,"head_sha":"def","event":"push","head_branch":null,"conclusion":null,"created_at":"2026-12-02T08:00:00Z","updated_at":"2026-12-02T08:05:00Z"}"#;
    let skipped = r#"{"name":"rust","head_sha":"x","created_at":"2026-12-02T08:00:00Z"}"#;
    let text = format!(
        r#"{{"total_count":40,"workflow_runs":[{},{minimal},{skipped}]}}"#,
        run_json("")
    );
    let page = runs(&text).expect("runs");
    assert_eq!(page.count, 3);
    assert_eq!(page.total, 40);
    assert_eq!(page.runs.len(), 2);
    let full = &page.runs[0];
    assert_eq!(full.id, 7);
    assert_eq!(full.workflow, "rust");
    assert_eq!(full.sha, "abc");
    assert_eq!(full.branch, "main");
    assert_eq!(full.event, "push");
    assert_eq!(full.conclusion.as_deref(), Some("success"));
    assert_eq!(full.attempt, 1);
    assert_eq!(full.created, at(12, 1, 8, 0));
    assert_eq!(full.started, at(12, 1, 8, 0) + 5);
    assert_eq!(full.updated, at(12, 1, 8, 10));
    let bare = &page.runs[1];
    assert_eq!(bare.workflow, "unknown");
    assert_eq!(bare.branch, "");
    assert_eq!(bare.conclusion, None);
    assert_eq!(bare.attempt, 1);
    assert_eq!(bare.started, bare.created);
}

#[test]
fn runs_cut_long_text_fields() {
    let long = "x".repeat(300);
    let row = format!(
        r#"{{"id":1,"name":"{long}","head_sha":"abc","head_branch":"{long}","event":"{long}","conclusion":"{long}","created_at":"2026-12-02T08:00:00Z","updated_at":"2026-12-02T08:05:00Z"}}"#
    );
    let page = runs(&format!(r#"{{"total_count":1,"workflow_runs":[{row}]}}"#)).expect("runs");
    let run = &page.runs[0];
    assert_eq!(run.workflow.len(), 100);
    assert_eq!(run.branch.len(), 100);
    assert_eq!(run.event.len(), 100);
    assert_eq!(run.conclusion.as_deref().map(str::len), Some(100));
}

#[test]
fn runs_keep_the_attempt_number() {
    let text = format!(
        r#"{{"total_count":1,"workflow_runs":[{}]}}"#,
        run_json(r#","run_attempt":3"#).replace(r#""run_attempt":1,"#, "")
    );
    assert_eq!(runs(&text).expect("runs").runs[0].attempt, 3);
}

#[test]
fn runs_reject_what_is_not_a_run_list() {
    assert!(runs("[]").is_err());
    assert!(runs(r#"{"total_count":1}"#).is_err());
    assert!(runs("nope").is_err());
}

#[test]
fn an_issue_reply_gives_its_creation_time() {
    let text = r#"{"number":7,"created_at":"2026-11-28T09:00:00Z","title":"x"}"#;
    assert_eq!(issue_created(text), Ok(at(11, 28, 9, 0)));
    assert!(issue_created("{}").is_err());
    assert!(issue_created(r#"{"created_at":"yesterday"}"#).is_err());
}

#[test]
fn a_repository_reply_gives_a_valid_default_branch() {
    assert_eq!(
        default_branch(r#"{"default_branch":"main","name":"hello"}"#),
        Ok("main".to_string())
    );
    assert_eq!(
        default_branch(r#"{"default_branch":"release/1.x"}"#),
        Ok("release/1.x".to_string())
    );
    for bad in [
        r#"{"default_branch":"-x"}"#,
        r#"{"default_branch":"a..b"}"#,
        r#"{"default_branch":""}"#,
        r#"{"default_branch":null}"#,
        r#"{}"#,
    ] {
        assert_eq!(
            default_branch(bad),
            Err(Error::Unreadable("the default branch")),
            "{bad}"
        );
    }
}

#[test]
fn pull_files_mark_a_removed_file_and_a_weakening_patch() {
    let body = r#"[{"filename":"a_tests.rs","status":"removed","additions":0,"deletions":4},{"filename":"b_tests.rs","status":"modified","additions":1,"deletions":0,"patch":"@@\n+#[ignore]\n"}]"#;
    let page = super::wire::pull_files(body).unwrap();
    assert!(page.files[0].removed && !page.files[0].weakened);
    assert!(page.files[1].weakened && !page.files[1].removed);
}
