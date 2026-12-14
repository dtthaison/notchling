use super::fake::FakeGitHub;
use super::http::Response;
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
