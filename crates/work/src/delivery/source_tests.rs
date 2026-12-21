use super::config::MAX_BYTES;
use super::date::days_from_civil;
use super::source::{Source, MAX_PAGES};
use crate::github::http::{JSON, RAW};
use crate::github::{Error, FakeGitHub, Repo, Request};

const REPO: &str = include_str!("../../tests/fixtures/github/delivery_repo.json");
const ISSUE: &str = include_str!("../../tests/fixtures/github/delivery_issue.json");
const CONFIG: &str = include_str!("../../tests/fixtures/github/delivery_config.json");

const PULLS: &str = "repos/octo/hello/pulls";
const RUNS: &str = "repos/octo/hello/actions/runs";
const CONTENTS: &str = "repos/octo/hello/contents/.notchling/delivery.json";

fn repo() -> Repo {
    Repo::parse("octo/hello").expect("repo")
}

fn at(month: u32, day: u32, hour: u64) -> u64 {
    let days = u64::try_from(days_from_civil(2026, month, day)).expect("after 1970");
    days * 86_400 + hour * 3600
}

fn pull_row(number: u64, merged: Option<&str>, updated: &str, base: &str) -> String {
    let merged = merged.map_or("null".to_string(), |m| format!("\"{m}\""));
    format!(
        r#"{{"number":{number},"title":"T{number}","body":null,"created_at":"2026-11-01T08:00:00Z","updated_at":"{updated}","merged_at":{merged},"base":{{"ref":"{base}"}}}}"#
    )
}

fn merged_rows(first: u64, count: u64, merged: &str) -> Vec<String> {
    (first..first + count)
        .map(|n| pull_row(n, Some(merged), merged, "main"))
        .collect()
}

fn array(rows: &[String]) -> String {
    format!("[{}]", rows.join(","))
}

fn run_row(id: u64, created: &str, conclusion: &str) -> String {
    format!(
        r#"{{"id":{id},"name":"rust","head_branch":"main","head_sha":"abc","event":"push","conclusion":"{conclusion}","run_attempt":1,"created_at":"{created}","run_started_at":"{created}","updated_at":"{created}"}}"#
    )
}

fn runs_body(total: u64, rows: &[String]) -> String {
    format!(
        r#"{{"total_count":{total},"workflow_runs":[{}]}}"#,
        rows.join(",")
    )
}

fn run_rows(first: u64, count: u64, created: &str) -> Vec<String> {
    (first..first + count)
        .map(|id| run_row(id, created, "success"))
        .collect()
}

fn query<'a>(request: &'a Request, key: &str) -> Option<&'a str> {
    request
        .query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn pages_asked(gh: &FakeGitHub) -> Vec<String> {
    gh.transport()
        .requests()
        .iter()
        .filter_map(|r| query(r, "page").map(str::to_string))
        .collect()
}

#[test]
fn the_default_branch_comes_from_the_repository_reply() {
    let gh = FakeGitHub::fake();
    gh.transport().ok("repos/octo/hello", REPO, None);
    assert_eq!(gh.default_branch(&repo()), Ok("main".to_string()));
    let seen = gh.transport().requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "repos/octo/hello");
    assert_eq!(seen[0].accept, JSON);
    assert!(seen[0].query.is_empty());
}

#[test]
fn a_default_branch_that_is_not_a_branch_name_is_unreadable() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello", r#"{"default_branch":"a..b"}"#, None);
    assert_eq!(
        gh.default_branch(&repo()),
        Err(Error::Unreadable("the default branch"))
    );
}

#[test]
fn the_config_is_read_raw_from_the_named_branch() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(CONTENTS, CONFIG, None);
    assert_eq!(
        gh.config_text(&repo(), "main"),
        Ok(Some(CONFIG.to_string()))
    );
    let seen = gh.transport().requests();
    assert_eq!(seen[0].path, CONTENTS);
    assert_eq!(seen[0].accept, RAW);
    assert_eq!(query(&seen[0], "ref"), Some("main"));
}

#[test]
fn a_missing_config_is_none() {
    let gh = FakeGitHub::fake();
    gh.transport().status(CONTENTS, 404, &[]);
    assert_eq!(gh.config_text(&repo(), "main"), Ok(None));
}

#[test]
fn a_config_over_the_limit_is_returned_as_it_is() {
    let gh = FakeGitHub::fake();
    let big = "x".repeat(MAX_BYTES + 1);
    gh.transport().ok(CONTENTS, &big, None);
    assert_eq!(gh.config_text(&repo(), "main"), Ok(Some(big)));
}

#[test]
fn a_branch_with_odd_characters_is_refused_before_any_request() {
    let gh = FakeGitHub::fake();
    for branch in ["", "-x", "a..b", "a b", "a?b=c", "x/", "a#b"] {
        assert_eq!(
            gh.config_text(&repo(), branch),
            Err(Error::Invalid("branch")),
            "{branch}"
        );
    }
    assert!(gh.transport().requests().is_empty());
}

#[test]
fn a_refused_config_read_is_forbidden() {
    let gh = FakeGitHub::fake();
    gh.transport().status(CONTENTS, 403, &[]);
    assert_eq!(gh.config_text(&repo(), "main"), Err(Error::Forbidden));
}

#[test]
fn paging_stops_at_the_page_that_reaches_back_before_since() {
    let gh = FakeGitHub::fake();
    let first = array(&merged_rows(1000, 100, "2026-12-03T10:00:00Z"));
    let mut second_rows = merged_rows(2000, 99, "2026-12-02T10:00:00Z");
    second_rows.push(pull_row(
        1,
        Some("2026-11-30T10:00:00Z"),
        "2026-11-30T10:00:00Z",
        "main",
    ));
    let second = array(&second_rows);
    let third = array(&merged_rows(3000, 100, "2026-12-02T10:00:00Z"));
    let key = |page: u32| {
        format!("{PULLS}?state=closed&sort=updated&direction=desc&per_page=100&page={page}")
    };
    gh.transport()
        .ok(&key(1), &first, None)
        .ok(&key(2), &second, None)
        .ok(&key(3), &third, None);
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert_eq!(got.value.len(), 199);
    assert!(!got.truncated);
    assert_eq!(pages_asked(&gh), ["1", "2"]);
}

#[test]
fn paging_stops_at_a_short_page() {
    let gh = FakeGitHub::fake();
    let first = array(&merged_rows(1000, 100, "2026-12-03T10:00:00Z"));
    let second = array(&merged_rows(2000, 3, "2026-12-02T10:00:00Z"));
    let key = |page: u32| {
        format!("{PULLS}?state=closed&sort=updated&direction=desc&per_page=100&page={page}")
    };
    gh.transport()
        .ok(&key(1), &first, None)
        .ok(&key(2), &second, None);
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert_eq!(got.value.len(), 103);
    assert!(!got.truncated);
    assert_eq!(pages_asked(&gh), ["1", "2"]);
}

#[test]
fn a_full_page_that_reaches_back_before_since_is_not_truncated() {
    let gh = FakeGitHub::fake();
    let mut rows = merged_rows(1000, 99, "2026-12-03T10:00:00Z");
    rows.push(pull_row(
        1,
        Some("2026-11-20T10:00:00Z"),
        "2026-11-20T10:00:00Z",
        "main",
    ));
    gh.transport().ok(PULLS, &array(&rows), None);
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert_eq!(got.value.len(), 99);
    assert!(!got.truncated);
    assert_eq!(gh.transport().requests().len(), 1);
}

#[test]
fn pulls_are_filtered_by_base_branch_and_merge_time() {
    let since = at(12, 1, 0);
    let rows = [
        pull_row(
            1,
            Some("2026-12-03T10:00:00Z"),
            "2026-12-03T10:00:00Z",
            "main",
        ),
        pull_row(
            2,
            Some("2026-12-03T09:00:00Z"),
            "2026-12-03T09:00:00Z",
            "release",
        ),
        pull_row(3, None, "2026-12-03T08:00:00Z", "main"),
        pull_row(
            4,
            Some("2026-11-29T09:00:00Z"),
            "2026-12-03T07:00:00Z",
            "main",
        ),
        pull_row(
            5,
            Some("2026-12-01T00:00:00Z"),
            "2026-12-02T07:00:00Z",
            "main",
        ),
        pull_row(
            6,
            Some("2026-11-30T23:59:59Z"),
            "2026-12-02T06:00:00Z",
            "main",
        ),
    ];
    let gh = FakeGitHub::fake();
    gh.transport().ok(PULLS, &array(&rows), None);
    let got = gh.merged_pulls(&repo(), "main", since).expect("pulls");
    let numbers: Vec<u64> = got.value.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [1, 5]);
    assert!(!got.truncated);
}

#[test]
fn a_pull_reply_carries_the_closed_issues_of_each_pull() {
    let row = r#"[{"number":9,"title":"Fix it","body":"Fixes #3 and closes #4","created_at":"2026-12-02T08:00:00Z","updated_at":"2026-12-02T09:00:00Z","merged_at":"2026-12-02T09:00:00Z","base":{"ref":"main"}}]"#;
    let gh = FakeGitHub::fake();
    gh.transport().ok(PULLS, row, None);
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert_eq!(got.value.len(), 1);
    assert_eq!(got.value[0].closes, vec![3, 4]);
    assert_eq!(got.value[0].created, at(12, 2, 8));
    assert_eq!(got.value[0].merged, at(12, 2, 9));
}

#[test]
fn the_page_cap_marks_the_pulls_truncated() {
    let gh = FakeGitHub::fake();
    for page in 1..=MAX_PAGES {
        let body = array(&merged_rows(
            1000 * u64::from(page),
            100,
            "2026-12-03T10:00:00Z",
        ));
        let key =
            format!("{PULLS}?state=closed&sort=updated&direction=desc&per_page=100&page={page}");
        gh.transport().ok(&key, &body, None);
    }
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert!(got.truncated);
    assert_eq!(got.value.len(), 100 * MAX_PAGES as usize);
    assert_eq!(gh.transport().requests().len(), MAX_PAGES as usize);
    assert_eq!(pages_asked(&gh).last().map(String::as_str), Some("30"));
}

#[test]
fn the_pull_requests_carry_the_expected_queries() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(PULLS, "[]", None);
    gh.merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    let seen = gh.transport().requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, PULLS);
    assert_eq!(seen[0].accept, JSON);
    assert_eq!(seen[0].etag, None);
    assert_eq!(query(&seen[0], "state"), Some("closed"));
    assert_eq!(query(&seen[0], "sort"), Some("updated"));
    assert_eq!(query(&seen[0], "direction"), Some("desc"));
    assert_eq!(query(&seen[0], "per_page"), Some("100"));
    assert_eq!(query(&seen[0], "page"), Some("1"));
}

#[test]
fn pull_errors_are_mapped() {
    let gh = FakeGitHub::fake();
    gh.transport().status(PULLS, 403, &[]);
    assert_eq!(
        gh.merged_pulls(&repo(), "main", 0).map(|f| f.value.len()),
        Err(Error::Forbidden)
    );
    let gh = FakeGitHub::fake();
    gh.transport().status(PULLS, 404, &[]);
    assert_eq!(
        gh.merged_pulls(&repo(), "main", 0).map(|f| f.value.len()),
        Err(Error::NotFound)
    );
    let gh = FakeGitHub::fake();
    gh.transport().status(PULLS, 502, &[]);
    assert_eq!(
        gh.merged_pulls(&repo(), "main", 0).map(|f| f.value.len()),
        Err(Error::Server(502))
    );
    let gh = FakeGitHub::fake();
    gh.transport().ok(PULLS, "<html>", None);
    assert!(gh.merged_pulls(&repo(), "main", 0).is_err());
}

#[test]
fn the_run_requests_carry_the_expected_queries() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(RUNS, &runs_body(0, &[]), None);
    let got = gh.runs(&repo(), at(12, 1, 12)).expect("runs");
    assert!(got.value.is_empty());
    assert!(!got.truncated);
    let seen = gh.transport().requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, RUNS);
    assert_eq!(seen[0].accept, JSON);
    assert_eq!(query(&seen[0], "status"), Some("completed"));
    assert_eq!(query(&seen[0], "created"), Some(">=2026-12-01"));
    assert_eq!(query(&seen[0], "per_page"), Some("100"));
    assert_eq!(query(&seen[0], "page"), Some("1"));
}

#[test]
fn runs_created_before_since_on_the_same_day_are_dropped() {
    let rows = [
        run_row(1, "2026-12-01T08:00:00Z", "success"),
        run_row(2, "2026-12-01T13:00:00Z", "failure"),
        run_row(3, "2026-12-02T09:00:00Z", "cancelled"),
    ];
    let gh = FakeGitHub::fake();
    gh.transport().ok(RUNS, &runs_body(3, &rows), None);
    let got = gh.runs(&repo(), at(12, 1, 12)).expect("runs");
    let ids: Vec<u64> = got.value.iter().map(|r| r.id).collect();
    assert_eq!(ids, [2, 3]);
    assert!(!got.truncated);
}

#[test]
fn a_total_larger_than_the_rows_fetched_marks_the_runs_truncated() {
    let rows = [run_row(1, "2026-12-02T08:00:00Z", "success")];
    let gh = FakeGitHub::fake();
    gh.transport().ok(RUNS, &runs_body(1200, &rows), None);
    let got = gh.runs(&repo(), at(12, 1, 0)).expect("runs");
    assert_eq!(got.value.len(), 1);
    assert!(got.truncated);
}

#[test]
fn run_paging_continues_over_full_pages_and_stops_at_a_short_one() {
    let first = runs_body(105, &run_rows(1, 100, "2026-12-02T08:00:00Z"));
    let second = runs_body(105, &run_rows(101, 5, "2026-12-02T08:00:00Z"));
    let key = |page: u32| {
        format!("{RUNS}?status=completed&created=>=2026-12-01&per_page=100&page={page}")
    };
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok(&key(1), &first, None)
        .ok(&key(2), &second, None);
    let got = gh.runs(&repo(), at(12, 1, 0)).expect("runs");
    assert_eq!(got.value.len(), 105);
    assert!(!got.truncated);
    assert_eq!(pages_asked(&gh), ["1", "2"]);
}

#[test]
fn the_page_cap_marks_the_runs_truncated() {
    let gh = FakeGitHub::fake();
    for page in 1..=MAX_PAGES {
        let body = runs_body(
            100_000,
            &run_rows(1000 * u64::from(page), 100, "2026-12-02T08:00:00Z"),
        );
        let key = format!("{RUNS}?status=completed&created=>=2026-12-01&per_page=100&page={page}");
        gh.transport().ok(&key, &body, None);
    }
    let got = gh.runs(&repo(), at(12, 1, 0)).expect("runs");
    assert!(got.truncated);
    assert_eq!(got.value.len(), 100 * MAX_PAGES as usize);
    assert_eq!(gh.transport().requests().len(), MAX_PAGES as usize);
}

#[test]
fn the_page_cap_alone_marks_the_runs_truncated_even_when_the_total_matches() {
    let gh = FakeGitHub::fake();
    let page = runs_body(3000, &run_rows(1, 100, "2026-12-02T08:00:00Z"));
    gh.transport().ok(RUNS, &page, None);
    let got = gh.runs(&repo(), at(12, 1, 0)).expect("runs");
    assert!(got.truncated);
}

#[test]
fn run_errors_are_mapped() {
    let gh = FakeGitHub::fake();
    gh.transport().status(RUNS, 403, &[]);
    assert_eq!(
        gh.runs(&repo(), 0).map(|f| f.value.len()),
        Err(Error::Forbidden)
    );
    let gh = FakeGitHub::fake();
    gh.transport().ok(RUNS, "[]", None);
    assert!(gh.runs(&repo(), 0).is_err());
}

#[test]
fn an_issue_gives_its_creation_time() {
    let gh = FakeGitHub::fake();
    gh.transport().ok("repos/octo/hello/issues/7", ISSUE, None);
    assert_eq!(gh.issue_created(&repo(), 7), Ok(Some(at(11, 28, 9))));
    let seen = gh.transport().requests();
    assert_eq!(seen[0].path, "repos/octo/hello/issues/7");
    assert_eq!(seen[0].accept, JSON);
}

#[test]
fn a_missing_issue_is_none() {
    let gh = FakeGitHub::fake();
    gh.transport().status("repos/octo/hello/issues/5", 404, &[]);
    assert_eq!(gh.issue_created(&repo(), 5), Ok(None));
}

#[test]
fn issue_zero_is_invalid_and_a_refusal_is_forbidden() {
    let gh = FakeGitHub::fake();
    assert_eq!(gh.issue_created(&repo(), 0), Err(Error::Invalid("number")));
    assert!(gh.transport().requests().is_empty());
    gh.transport().status("repos/octo/hello/issues/8", 403, &[]);
    assert_eq!(gh.issue_created(&repo(), 8), Err(Error::Forbidden));
}

#[test]
fn a_pull_seen_on_two_pages_is_counted_once() {
    let gh = FakeGitHub::fake();
    let first = array(&merged_rows(1000, 100, "2026-12-03T10:00:00Z"));
    let mut second_rows = merged_rows(1099, 2, "2026-12-03T10:00:00Z");
    second_rows.push(pull_row(
        1,
        Some("2026-11-30T10:00:00Z"),
        "2026-11-30T10:00:00Z",
        "main",
    ));
    let second = array(&second_rows);
    let key = |page: u32| {
        format!("{PULLS}?state=closed&sort=updated&direction=desc&per_page=100&page={page}")
    };
    gh.transport()
        .ok(&key(1), &first, None)
        .ok(&key(2), &second, None);
    let got = gh
        .merged_pulls(&repo(), "main", at(12, 1, 0))
        .expect("pulls");
    assert_eq!(got.value.len(), 101);
}

#[test]
fn a_run_seen_on_two_pages_is_counted_once() {
    let gh = FakeGitHub::fake();
    let first = runs_body(101, &run_rows(500, 100, "2026-12-03T10:00:00Z"));
    let second = runs_body(0, &run_rows(599, 2, "2026-12-03T10:00:00Z"));
    let key = |page: u32| {
        format!("{RUNS}?status=completed&created=>=2026-12-01&per_page=100&page={page}")
    };
    gh.transport()
        .ok(&key(1), &first, None)
        .ok(&key(2), &second, None);
    let got = gh.runs(&repo(), at(12, 1, 0)).expect("runs");
    assert_eq!(got.value.len(), 101);
    assert!(!got.truncated);
}

const QUARANTINE: &str = "repos/octo/hello/contents/.notchling/quarantine.json";

#[test]
fn a_file_is_read_raw_from_the_branch() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(QUARANTINE, "[]", None);
    assert_eq!(
        gh.file_text(&repo(), "main", ".notchling/quarantine.json"),
        Ok(Some("[]".to_string()))
    );
    let seen = gh.transport().requests();
    assert_eq!(seen[0].path, QUARANTINE);
    assert_eq!(seen[0].accept, RAW);
    assert_eq!(query(&seen[0], "ref"), Some("main"));
}

#[test]
fn a_missing_file_is_none() {
    let gh = FakeGitHub::fake();
    gh.transport().status(QUARANTINE, 404, &[]);
    assert_eq!(
        gh.file_text(&repo(), "main", ".notchling/quarantine.json"),
        Ok(None)
    );
}

#[test]
fn a_path_or_branch_that_climbs_or_has_odd_characters_is_refused_before_any_request() {
    let gh = FakeGitHub::fake();
    let long = "x".repeat(201);
    for path in [
        "",
        "/a",
        "a/../b",
        "a//b",
        "a b",
        "a?b",
        "./a",
        "a/",
        long.as_str(),
    ] {
        assert_eq!(
            gh.file_text(&repo(), "main", path),
            Err(Error::Invalid("path")),
            "{path}"
        );
    }
    assert_eq!(
        gh.file_text(&repo(), "a b", "a.json"),
        Err(Error::Invalid("path"))
    );
    assert!(gh.transport().requests().is_empty());
}
