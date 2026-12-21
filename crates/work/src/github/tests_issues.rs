use super::fake::FakeGitHub;
use super::http::Response;
use super::issues::PlanningStatus;
use super::*;

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

#[test]
fn issue_comments_follow_the_next_page_and_keep_authors() {
    let gh = FakeGitHub::fake();
    let first = r#"[{"id": 1, "user": {"login": "amy"}, "author_association": "OWNER", "created_at": "2026-12-01T10:00:00Z", "body": "one"}]"#;
    let second = r#"[{"id": 2, "user": null, "created_at": "2026-12-01T11:00:00Z", "body": null}]"#;
    gh.transport().respond(
        "repos/octo/hello/issues/4/comments?per_page=100&page=1",
        Response::new(
            200,
            &[("link", "<https://api.github.com/x?page=2>; rel=\"next\"")],
            first,
        ),
    );
    gh.transport().ok(
        "repos/octo/hello/issues/4/comments?per_page=100&page=2",
        second,
        None,
    );
    let comments = gh.issue_comments(&repo(), 4).unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].author, "amy");
    assert_eq!(comments[0].association, "OWNER");
    assert_eq!(comments[0].body.expose(), "one");
    assert_eq!(comments[1].author, "");
    assert_eq!(comments[1].body.expose(), "");
}

#[test]
fn unreadable_comments_are_an_error() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok("repos/octo/hello/issues/5/comments", "{\"x\": 1}", None);
    assert_eq!(
        gh.issue_comments(&repo(), 5),
        Err(Error::Unreadable("issue comments"))
    );
}

#[test]
fn issue_status_reads_the_status_and_the_planning_statuses() {
    let gh = FakeGitHub::fake();
    let body = r#"{"data": {"repository": {"issue": {"id": "I_9", "state": "CLOSED",
        "status": {"name": "In progress", "category": {"key": "in_progress"}}},
        "planningStatuses": {"nodes": [{"id": "S_t", "name": "Todo", "category": {"key": "planned"}},
        {"id": "S_n", "name": "Not planned", "category": {"key": "not_planned"}}]}}}}"#;
    gh.transport().ok("graphql", body, None);
    let status = gh.issue_status(&repo(), 9, true).unwrap();
    assert_eq!(status.id, "I_9");
    assert!(!status.open);
    assert_eq!(status.name.as_deref(), Some("In progress"));
    assert_eq!(status.category.as_deref(), Some("in_progress"));
    assert_eq!(status.statuses.len(), 2);
    assert!(status.statuses[0].matches("Todo"));
    assert!(!status.statuses[0].matches("Not planned"));
    assert!(status.statuses[1].matches("Not planned"));
}

#[test]
fn a_graphql_errors_reply_is_unreadable() {
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "graphql",
        r#"{"data": null, "errors": [{"message": "Field 'status' doesn't exist"}]}"#,
        None,
    );
    assert_eq!(
        gh.issue_status(&repo(), 9, false),
        Err(Error::Unreadable("issue status"))
    );
}

#[test]
fn a_rate_limited_graphql_reply_is_a_rate_limit() {
    let body = r#"{"data": null, "errors": [{"type": "RATE_LIMITED", "message": "API rate limit exceeded"}]}"#;
    let gh = FakeGitHub::fake();
    gh.transport().ok("graphql", body, None);
    assert_eq!(
        gh.issue_status(&repo(), 9, false),
        Err(Error::RateLimited(Backoff::NONE))
    );
    let gh = FakeGitHub::fake();
    gh.transport().ok("graphql", body, None);
    assert_eq!(
        gh.pull_closing(&repo(), 50),
        Err(Error::RateLimited(Backoff::NONE))
    );
}

#[test]
fn branches_matching_reads_the_refs_and_follows_pages() {
    let gh = FakeGitHub::fake();
    let first = Response::new(
        200,
        &[("link", "<https://api.github.com/x?page=2>; rel=\"next\"")],
        r#"[{"ref": "refs/heads/agent/142-x", "object": {"sha": "a"}}]"#,
    );
    gh.transport().respond(
        "repos/octo/hello/git/matching-refs/heads/agent/?per_page=100",
        first,
    );
    gh.transport().ok(
        "repos/octo/hello/git/matching-refs/heads/agent/?per_page=100&page=2",
        r#"[{"ref": "refs/heads/agent/7-y"}]"#,
        None,
    );
    let names: Vec<String> = gh
        .branches_matching(&repo(), "agent/", None)
        .unwrap()
        .fresh()
        .unwrap()
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(names, ["agent/142-x", "agent/7-y"]);
}

#[test]
fn branches_matching_refuses_odd_prefixes() {
    let gh = FakeGitHub::fake();
    for prefix in ["", "/agent", "../x", "a b", "a?b"] {
        assert!(matches!(
            gh.branches_matching(&repo(), prefix, None),
            Err(Error::Invalid(_))
        ));
    }
}

#[test]
fn pull_closing_keeps_the_issues_of_this_repository() {
    let gh = FakeGitHub::fake();
    let body = r#"{"data": {"repository": {"pullRequest": {"closingIssuesReferences": {"nodes": [
        {"number": 142, "repository": {"nameWithOwner": "octo/hello"}},
        {"number": 9, "repository": {"nameWithOwner": "octo/other"}}]}}}}}"#;
    gh.transport().ok("graphql", body, None);
    assert_eq!(gh.pull_closing(&repo(), 50).unwrap(), [142]);
    assert!(gh.transport().graphql_requests()[0].read_only());
    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "graphql",
        r#"{"data": {"repository": {"pullRequest": null}}}"#,
        None,
    );
    assert_eq!(
        gh.pull_closing(&repo(), 50),
        Err(Error::Unreadable("closing references"))
    );
}

#[test]
fn the_planning_statuses_of_work_status_match_by_name_and_category() {
    let status = |name: &str, category: &str| PlanningStatus {
        id: "S".into(),
        name: name.into(),
        category: category.into(),
    };
    assert!(status("In progress", "in_progress").matches("In progress"));
    assert!(status("In review", "started").matches("In review"));
    assert!(!status("In review", "done").matches("In review"));
    assert!(!status("In progress", "in_progress").matches("In review"));
}
