use super::*;
use crate::github_watch::read::VAULT_OFF;
use notchling_work::github::{Error, FakeGitHub, STATUS_ROUTE};

#[path = "build_ci_status_tests.rs"]
mod status;

const ROUTE: &str = "repos/owner/repo/commits/";
const GATE_WAITS: &str = r#"{"total_count":2,"check_runs":[
    {"name":"test","status":"completed","conclusion":"success"},
    {"name":"delivery-gate","status":"in_progress","conclusion":null}]}"#;
const GATE_ALONE: &str = r#"{"total_count":1,"check_runs":[
    {"name":"delivery-gate","status":"in_progress","conclusion":null}]}"#;

const NO_STATUS: &str = r#"{"statuses":[]}"#;

const POLL: Duration = Duration::from_millis(1);

fn waited(script: Vec<Result<Ci, BuildFailure>>, limit: Duration) -> (CiWait, usize) {
    let ci = FakeCi::new();
    for reply in script {
        ci.enqueue(reply);
    }
    let end = wait_ci(&*ci, "o/n", "abc", &CancelToken::default(), POLL, limit);
    (end, ci.asked().len())
}

fn failed(reason: &'static str) -> Result<Ci, BuildFailure> {
    Err(BuildFailure { reason })
}

#[test]
fn a_failed_read_does_not_end_the_wait() {
    let script = vec![
        Ok(Ci::Pending),
        failed("github_down"),
        failed("ci_read"),
        failed("github_rate"),
        Ok(Ci::Pending),
        Ok(Ci::Green),
        Ok(Ci::Green),
    ];
    let end = waited(script, Duration::from_secs(5));
    assert_eq!(end, (CiWait::Green, 7));
}

#[test]
fn one_green_read_is_not_enough() {
    let script = vec![
        Ok(Ci::Green),
        Ok(Ci::Pending),
        Ok(Ci::Green),
        Ok(Ci::Red(vec!["late".into()])),
    ];
    let end = waited(script, Duration::from_secs(5));
    assert_eq!(end, (CiWait::Red(vec!["late".into()]), 4));

    let end = waited(vec![Ok(Ci::Green)], Duration::ZERO);
    assert_eq!(end, (CiWait::Green, 2));
}

#[test]
fn at_the_deadline_the_wait_says_whether_github_answered() {
    let (end, _) = waited(vec![failed("github_down")], Duration::ZERO);
    assert_eq!(end, CiWait::Unread("github_down"));
    let (end, _) = waited(vec![Ok(Ci::Pending)], Duration::ZERO);
    assert_eq!(end, CiWait::Timeout);
}

fn read(github: FakeGitHub) -> Result<Ci, BuildFailure> {
    GithubCi(Arc::new(github)).ci("owner/repo", &"a".repeat(40))
}

#[test]
fn a_check_that_waits_for_the_approval_does_not_hold_the_build() {
    for (body, want) in [(GATE_WAITS, Ci::Green), (GATE_ALONE, Ci::Pending)] {
        let github = FakeGitHub::fake();
        let t = github.transport();
        t.ok(ROUTE, body, None);
        t.ok(STATUS_ROUTE, NO_STATUS, None);
        assert_eq!(read(github), Ok(want));
    }
}

#[test]
fn a_failed_read_names_its_cause() {
    for (error, reason) in [
        (Error::Server(502), "github_down"),
        (Error::Unavailable(VAULT_OFF), "vault_off"),
        (Error::NotFound, "github_not_found"),
        (Error::Forbidden, "checks_forbidden"),
        (Error::Unreadable("x"), "ci_read"),
    ] {
        let github = FakeGitHub::fake();
        github.transport().fail(ROUTE, error);
        assert_eq!(read(github), failed(reason));
    }
}

#[test]
fn a_refused_read_of_the_statuses_names_that_permission() {
    for (error, reason) in [
        (Error::Forbidden, "statuses_forbidden"),
        (Error::NotFound, "github_not_found"),
        (Error::Server(502), "github_down"),
    ] {
        let github = FakeGitHub::fake();
        let none = r#"{"total_count":0,"check_runs":[]}"#;
        github.transport().ok(ROUTE, none, None);
        github.transport().fail(STATUS_ROUTE, error);
        assert_eq!(read(github), failed(reason));
    }
}

#[test]
fn a_key_that_is_not_there_ends_the_wait_at_once() {
    for reason in [
        "vault_off",
        "key_not_released",
        "key_denied",
        "no_app_id",
        "checks_forbidden",
        "statuses_forbidden",
    ] {
        let end = waited(vec![failed(reason)], Duration::from_secs(5));
        assert_eq!(end, (CiWait::Unread(reason), 1));
    }
}
