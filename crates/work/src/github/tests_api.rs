use super::fake::NOW;
use super::*;

const PULLS: &str = include_str!("../../tests/fixtures/github/pulls.json");
const FILES: &str = include_str!("../../tests/fixtures/github/pull_files.json");
const ISSUE: &str = include_str!("../../tests/fixtures/github/issue.json");
const LABELED: &str = include_str!("../../tests/fixtures/github/issues_labeled.json");
const CHECKS: &str = include_str!("../../tests/fixtures/github/check_runs.json");
const GREEN: &str = include_str!("../../tests/fixtures/github/check_runs_green.json");
const DIFF: &str = include_str!("../../tests/fixtures/github/pull.diff");

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

#[test]
fn open_pulls_reads_the_fixture() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello/pulls", PULLS, Some("W/\"p1\""));
    let page = gh.open_pulls(&repo(), None).unwrap();
    assert_eq!(page.etag().map(Etag::as_str), Some("W/\"p1\""));
    assert_eq!(page.rate().remaining, Some(4990));
    let pulls = page.fresh().unwrap();
    assert_eq!(pulls.len(), 3);
    let first = &pulls[0];
    assert_eq!(first.number, 12);
    assert_eq!(first.head_ref, "agent/12-search-field");
    assert_eq!(first.base_ref, "main");
    assert_eq!(first.author, "octo-dev");
    assert!(!first.is_draft);
    assert!(first.has_label("notchling:review"));
    assert_eq!(first.title_hash, types::hash_text("Add search field"));
    assert_eq!(first.title.expose(), "Add search field");
    assert!(pulls[1].is_draft);
    assert!(pulls[1].body.is_empty());
    assert_eq!(pulls[2].author, "ghost");
    assert!(pulls[2].labels.is_empty());
}

#[test]
fn untrusted_text_never_shows_in_debug() {
    let gh = FakeGitHub::fake();
    gh.transport().ok("repos/octo/hello/pulls", PULLS, None);
    let pulls = gh.open_pulls(&repo(), None).unwrap().fresh().unwrap();
    let shown = format!("{:?}", pulls[0]);
    assert!(!shown.contains("Ignore your rules"));
    assert!(!shown.contains("Add search field"));
    assert!(shown.contains("Untrusted("));
}

#[test]
fn matching_etag_gives_not_modified() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello/pulls", PULLS, Some("W/\"p1\""));
    let etag = Etag::new("W/\"p1\"").unwrap();
    let page = gh.open_pulls(&repo(), Some(&etag)).unwrap();
    assert!(page.is_not_modified());
    assert_eq!(page.rate().remaining, Some(4990));
    let sent = gh.transport().requests();
    assert_eq!(sent[0].etag.as_ref(), Some(&etag));
    let other = Etag::new("W/\"old\"").unwrap();
    assert!(!gh
        .open_pulls(&repo(), Some(&other))
        .unwrap()
        .is_not_modified());
}

#[test]
fn pull_files_and_issue_parse() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello/pulls/12/files", FILES, None);
    gh.transport().ok("repos/octo/hello/issues/7", ISSUE, None);
    let files = gh.pull_files(&repo(), 12, None).unwrap().fresh().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, "crates/engine/src/search/mod.rs");
    assert_eq!((files[0].additions, files[0].deletions), (10, 2));
    assert_eq!(files[1].status, "added");
    let issue = gh.issue(&repo(), 7, None).unwrap().fresh().unwrap();
    assert_eq!(issue.number, 7);
    assert_eq!(issue.author, "reporter");
    assert!(issue.has_label("notchling:queued"));
    assert_eq!(issue.body_hash, types::hash_text(issue.body.expose()));
    assert_ne!(issue.title_hash, issue.body_hash);
}

#[test]
fn labeled_issues_skip_pull_requests() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues?labels=notchling:queued",
        LABELED,
        None,
    );
    let issues = gh
        .issues_with_label(&repo(), "notchling:queued", None)
        .unwrap()
        .fresh()
        .unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
}

#[test]
fn open_issues_are_newest_first_and_skip_pull_requests() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues?state=open&sort=created&direction=desc&per_page=100",
        LABELED,
        Some("W/\"o1\""),
    );
    let page = gh.open_issues(&repo(), None).unwrap();
    assert_eq!(page.etag().map(Etag::as_str), Some("W/\"o1\""));
    let issues = page.fresh().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
    let sent = gh.transport().requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "repos/octo/hello/issues");
    assert!(sent[0].query.iter().all(|(k, _)| k != "labels"));
}

#[test]
fn closed_issues_are_the_latest_updated_and_skip_pull_requests() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues?state=closed&sort=updated&direction=desc&per_page=100",
        LABELED,
        None,
    );
    let issues = gh.closed_issues(&repo(), None).unwrap().fresh().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
    let sent = gh.transport().requests();
    assert_eq!(sent[0].path, "repos/octo/hello/issues");
    assert!(sent[0].query.iter().all(|(k, _)| k != "labels"));
}

#[test]
fn a_matching_etag_makes_the_issue_lists_not_modified() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues?state=open",
        LABELED,
        Some("W/\"o1\""),
    );
    gh.transport().ok(
        "repos/octo/hello/issues?state=closed",
        LABELED,
        Some("W/\"c1\""),
    );
    let open = Etag::new("W/\"o1\"").unwrap();
    let closed = Etag::new("W/\"c1\"").unwrap();
    assert!(gh
        .open_issues(&repo(), Some(&open))
        .unwrap()
        .is_not_modified());
    assert!(gh
        .closed_issues(&repo(), Some(&closed))
        .unwrap()
        .is_not_modified());
    assert!(!gh
        .open_issues(&repo(), Some(&closed))
        .unwrap()
        .is_not_modified());
}

#[test]
fn diff_is_capped_on_a_character_boundary() {
    let gh = FakeGitHub::fake();
    gh.transport().ok("repos/octo/hello/pulls/3", DIFF, None);
    let small = gh.pull_diff(&repo(), 3, None).unwrap().fresh().unwrap();
    assert!(!small.truncated);
    assert!(small.text.expose().starts_with("diff --git"));
    let request = &gh.transport().requests()[0];
    assert_eq!(request.accept, http::DIFF);

    let big = format!("{}é", "a".repeat(model::MAX_DIFF - 1));
    gh.transport().ok("repos/octo/hello/pulls/4", &big, None);
    let cut = gh.pull_diff(&repo(), 4, None).unwrap().fresh().unwrap();
    assert!(cut.truncated);
    assert_eq!(cut.text.len(), model::MAX_DIFF - 1);
}

#[test]
fn check_runs_are_counted() {
    let gh = FakeGitHub::fake();
    let sha = "1".repeat(40);
    gh.transport().ok(
        &format!("repos/octo/hello/commits/{sha}/check-runs"),
        CHECKS,
        None,
    );
    gh.transport()
        .ok("repos/octo/hello/commits/HEAD/check-runs", GREEN, None);
    let red = gh.check_runs(&repo(), &sha, None).unwrap().fresh().unwrap();
    assert_eq!(
        (red.total, red.passed, red.failed, red.pending),
        (5, 2, 2, 1)
    );
    assert_eq!(red.failing, vec!["clippy", "guard"]);
    assert!(!red.all_green());
    let green = gh
        .default_branch_ci(&repo(), None)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(green.all_green());
}

#[test]
fn a_truncated_check_list_is_not_green() {
    let gh = FakeGitHub::fake();
    let body = r#"{"total_count": 150, "check_runs": [{"name": "t", "status": "completed", "conclusion": "success"}]}"#;
    gh.transport()
        .ok("repos/octo/hello/commits/HEAD/check-runs", body, None);
    let sum = gh
        .default_branch_ci(&repo(), None)
        .unwrap()
        .fresh()
        .unwrap();
    assert!(sum.truncated);
    assert!(!sum.all_green());
}

#[test]
fn the_check_that_waits_for_the_users_approval_is_told_apart() {
    let gh = FakeGitHub::fake();
    let body = r#"{"total_count": 2, "check_runs": [
        {"name": "unit", "status": "completed", "conclusion": "success"},
        {"name": "delivery-gate", "status": "in_progress", "conclusion": null}
    ]}"#;
    gh.transport()
        .ok("repos/octo/hello/commits/HEAD/check-runs", body, None);
    let sum = gh
        .default_branch_ci(&repo(), None)
        .unwrap()
        .fresh()
        .unwrap();
    assert_eq!((sum.pending, sum.approval_pending), (1, 1));
    assert!(!sum.all_green());
    assert!(sum.green_besides_approval());
}

#[test]
fn the_approval_check_alone_is_not_green() {
    let gh = FakeGitHub::fake();
    let body = r#"{"total_count": 1, "check_runs": [
        {"name": "delivery-gate", "status": "in_progress", "conclusion": null}
    ]}"#;
    gh.transport()
        .ok("repos/octo/hello/commits/HEAD/check-runs", body, None);
    let sum = gh
        .default_branch_ci(&repo(), None)
        .unwrap()
        .fresh()
        .unwrap();
    assert_eq!((sum.pending, sum.approval_pending), (1, 1));
    assert!(!sum.green_besides_approval());
}

#[test]
fn bad_input_is_refused_before_any_request() {
    let gh = FakeGitHub::fake();
    assert_eq!(
        gh.pull_files(&repo(), 0, None),
        Err(Error::Invalid("number must be positive"))
    );
    assert!(gh.check_runs(&repo(), "main", None).is_err());
    assert!(gh.issues_with_label(&repo(), "a&b=c", None).is_err());
    assert!(gh.issues_with_label(&repo(), "", None).is_err());
    assert!(gh.transport().requests().is_empty());
}

#[test]
fn statuses_map_to_errors() {
    let gh = FakeGitHub::fake();
    let t = gh.transport();
    t.status("repos/octo/hello/issues/1", 404, &[]);
    t.status("repos/octo/hello/issues/2", 403, &[]);
    t.status("repos/octo/hello/issues/3", 502, &[]);
    t.status("repos/octo/hello/issues/4", 418, &[]);
    t.fail("repos/octo/hello/issues/5", Error::Timeout);
    assert_eq!(gh.issue(&repo(), 1, None), Err(Error::NotFound));
    assert_eq!(gh.issue(&repo(), 2, None), Err(Error::Forbidden));
    assert_eq!(gh.issue(&repo(), 3, None), Err(Error::Server(502)));
    assert_eq!(gh.issue(&repo(), 4, None), Err(Error::Status(418)));
    assert_eq!(gh.issue(&repo(), 5, None), Err(Error::Timeout));
    assert_eq!(
        gh.issue(&repo(), 6, None),
        Err(Error::Unavailable("no fake route"))
    );
}

#[test]
fn rate_limit_responses_carry_a_backoff() {
    let gh = FakeGitHub::fake();
    let t = gh.transport();
    t.status(
        "repos/octo/hello/issues/1",
        403,
        &[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", &(NOW + 300).to_string()),
        ],
    );
    t.status("repos/octo/hello/issues/2", 429, &[("retry-after", "42")]);
    t.status("repos/octo/hello/issues/3", 429, &[]);
    assert_eq!(
        gh.issue(&repo(), 1, None),
        Err(Error::RateLimited(Backoff {
            not_before: NOW + 301
        }))
    );
    assert_eq!(
        gh.issue(&repo(), 2, None),
        Err(Error::RateLimited(Backoff {
            not_before: NOW + 42
        }))
    );
    assert_eq!(
        gh.issue(&repo(), 3, None),
        Err(Error::RateLimited(Backoff {
            not_before: NOW + 60
        }))
    );
}

#[test]
fn unreadable_json_is_an_error_not_a_panic() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello/pulls", "{not json", None);
    assert!(matches!(
        gh.open_pulls(&repo(), None),
        Err(Error::Unreadable(_))
    ));
    gh.transport().ok("repos/octo/hello/issues/9", "[]", None);
    assert!(matches!(
        gh.issue(&repo(), 9, None),
        Err(Error::Unreadable(_))
    ));
}

#[test]
fn a_bad_head_sha_is_refused() {
    let gh = FakeGitHub::fake();
    let body = PULLS.replace("1111111111111111111111111111111111111111", "not-a-sha");
    gh.transport().ok("repos/octo/hello/pulls", &body, None);
    assert!(matches!(
        gh.open_pulls(&repo(), None),
        Err(Error::Unreadable(_))
    ));
}

#[test]
fn the_link_header_marks_more_pages() {
    let gh = FakeGitHub::fake();
    gh.transport().respond(
        "repos/octo/hello/pulls",
        Response::new(
            200,
            &[(
                "link",
                "<https://api.github.invalid/x?page=2>; rel=\"next\"",
            )],
            "[]",
        ),
    );
    match gh.open_pulls(&repo(), None).unwrap() {
        Page::Fresh { more, .. } => assert!(more),
        Page::NotModified { .. } => panic!("fresh expected"),
    }
}

#[test]
fn replies_are_served_in_order_then_the_last_repeats() {
    let gh = FakeGitHub::fake();
    let t = gh.transport();
    t.ok("repos/octo/hello/pulls", "[]", Some("\"a\""));
    t.ok("repos/octo/hello/pulls", PULLS, Some("\"b\""));
    assert!(gh
        .open_pulls(&repo(), None)
        .unwrap()
        .fresh()
        .unwrap()
        .is_empty());
    assert_eq!(
        gh.open_pulls(&repo(), None).unwrap().fresh().unwrap().len(),
        3
    );
    assert_eq!(
        gh.open_pulls(&repo(), None).unwrap().fresh().unwrap().len(),
        3
    );
}

#[test]
fn the_timeline_skips_non_objects_and_counts_them() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues/5/timeline?per_page=100&page=2",
        r#"[1, {"event":"labeled","created_at":"2026-11-08T10:00:00Z","label":{"name":"x"},"actor":{"login":"a"}}, "s"]"#,
        None,
    );
    let page = gh.issue_timeline(&repo(), 5, 2).unwrap().fresh().unwrap();
    assert_eq!(page.count, 3);
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0].label.as_deref(), Some("x"));
    assert_eq!(page.events[0].actor.as_deref(), Some("a"));
    assert_eq!(page.events[0].app_id, None);
}

#[test]
fn a_timeline_event_made_by_an_app_carries_the_app_id() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/octo/hello/issues/5/timeline?per_page=100&page=1",
        r#"[{"event":"labeled","label":{"name":"x"},"actor":{"login":"v[bot]"},"performed_via_github_app":{"id":77}}]"#,
        None,
    );
    let page = gh.issue_timeline(&repo(), 5, 1).unwrap().fresh().unwrap();
    assert_eq!(page.events[0].app_id, Some(77));
}

#[test]
fn the_timeline_refuses_a_page_out_of_range() {
    let gh = FakeGitHub::fake();
    assert!(matches!(
        gh.issue_timeline(&repo(), 5, 0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        gh.issue_timeline(&repo(), 5, 51),
        Err(Error::Invalid(_))
    ));
    assert!(gh.transport().requests().is_empty());
}

#[test]
fn the_edit_history_reads_times_in_seconds() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "graphql",
        r#"{"data":{"repository":{"issue":{"lastEditedAt":"2023-11-14T22:13:20Z","userContentEdits":{"nodes":[{"editedAt":"2023-11-14T22:13:20Z"}],"pageInfo":{"hasNextPage":false}}}}}}"#,
        None,
    );
    let edits = gh.issue_edits(&repo(), 5).unwrap().fresh().unwrap();
    assert_eq!(edits.last, Some(NOW));
    assert_eq!(edits.times, vec![NOW]);
    assert!(!edits.more);
    assert_eq!(gh.transport().graphql_requests()[0].number, 5);
}

#[test]
fn check_runs_are_read_over_every_page() {
    let gh = FakeGitHub::fake();
    let sha = "2".repeat(40);
    let path = format!("repos/octo/hello/commits/{sha}/check-runs");
    let next = "<https://api.github.com/x?page=2>; rel=\"next\"";
    let first = r#"{"total_count": 2, "check_runs": [
        {"id": 1, "name": "a", "status": "completed", "conclusion": "success"}]}"#;
    let second = r#"{"total_count": 2, "check_runs": [
        {"id": 2, "name": "b", "status": "completed", "conclusion": "failure"}]}"#;
    gh.transport()
        .respond(&path, Response::new(200, &[("link", next)], first));
    gh.transport()
        .ok(&format!("{path}?per_page=100&page=2"), second, None);
    let sum = gh.check_runs(&repo(), &sha, None).unwrap().fresh().unwrap();
    assert!(!sum.truncated);
    assert_eq!((sum.total, sum.passed, sum.failed), (2, 1, 1));
}

#[test]
fn a_cancelled_run_a_later_one_replaced_does_not_count() {
    let gh = FakeGitHub::fake();
    let body = r#"{"total_count": 4, "check_runs": [
        {"id": 1, "name": "a", "status": "completed", "conclusion": "cancelled"},
        {"id": 5, "name": "a", "status": "completed", "conclusion": "success"},
        {"id": 7, "name": "b", "status": "completed", "conclusion": "cancelled"},
        {"id": 9, "name": "c", "status": "completed", "conclusion": "failure"}]}"#;
    let sha = "3".repeat(40);
    gh.transport().ok(
        &format!("repos/octo/hello/commits/{sha}/check-runs"),
        body,
        None,
    );
    let sum = gh.check_runs(&repo(), &sha, None).unwrap().fresh().unwrap();
    assert!(!sum.truncated);
    assert_eq!((sum.total, sum.passed, sum.failed), (3, 1, 2));
    assert_eq!(sum.failing, vec!["b", "c"]);
}

#[test]
fn a_pull_is_merged_only_when_the_answer_says_when() {
    let read = |more: &str| {
        let sha = "a".repeat(40);
        let branch = |name| format!(r#"{{"sha":"{sha}","ref":"{name}"}}"#);
        let row = format!(
            r#"{{"number":4,"state":"closed","updated_at":"x",{more}"head":{},"base":{}}}"#,
            branch("topic"),
            branch("main")
        );
        super::wire::one_pull(&row).unwrap()
    };
    assert!(read(r#""merged_at":"2026-01-01T00:00:00Z","#).merged);
    assert!(!read(r#""merged_at":null,"#).merged);
    assert!(!read("").merged);
}
