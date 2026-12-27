use super::fake::FakeGitHub;
use super::{Error, GitHub, Repo, Response, RunState};

const RULES: &str = "repos/octo/hello/rules/branches/";
const BRANCHES: &str = "repos/octo/hello/branches/";
const OPEN: &str = r#"{"protected": false}"#;

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

fn needs(names: &[&str]) -> String {
    let listed: Vec<String> = names
        .iter()
        .map(|name| format!(r#"{{"context": "{name}", "integration_id": 1}}"#))
        .collect();
    format!(
        r#"[{{"type": "pull_request", "parameters": {{"required_approving_review_count": 0}}}},
            {{"type": "required_status_checks",
              "parameters": {{"required_status_checks": [{}]}}}}]"#,
        listed.join(",")
    )
}

#[test]
fn the_rules_and_the_older_protection_are_read_together() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok(&format!("{RULES}main"), &needs(&["unit", "deny"]), None)
        .ok(
            &format!("{BRANCHES}main"),
            r#"{"protected": true, "protection": {"required_status_checks":
                {"contexts": ["unit", "lint"], "enforcement_level": "everyone"}}}"#,
            None,
        );
    let names = gh.required_checks(&repo(), "main").unwrap();
    assert_eq!(names, vec!["deny", "lint", "unit"]);
}

#[test]
fn a_branch_nothing_protects_requires_nothing_and_its_slash_is_escaped() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok(&format!("{RULES}release%2F2"), "[]", None)
        .ok(&format!("{BRANCHES}release%2F2"), OPEN, None);
    let names = gh.required_checks(&repo(), "release/2").unwrap();
    assert!(names.is_empty());
    assert!(gh.required_checks(&repo(), "").is_err());
}

#[test]
fn every_page_of_the_rules_is_read() {
    let gh = FakeGitHub::fake();
    let next = "<https://api.github.com/x?page=2>; rel=\"next\"";
    let first = Response::new(200, &[("link", next)], &needs(&["unit"]));
    let main = format!("{RULES}main");
    gh.transport()
        .respond(&main, first)
        .ok(
            &format!("{main}?per_page=100&page=2"),
            &needs(&["deny"]),
            None,
        )
        .ok(&format!("{BRANCHES}main"), OPEN, None);
    let names = gh.required_checks(&repo(), "main").unwrap();
    assert_eq!(names, vec!["deny", "unit"]);
}

#[test]
fn what_cannot_be_known_is_an_error_not_an_empty_list() {
    let read = |rules: &str, branch: &str| {
        let gh = FakeGitHub::fake();
        gh.transport().ok(&format!("{RULES}main"), rules, None).ok(
            &format!("{BRANCHES}main"),
            branch,
            None,
        );
        gh.required_checks(&repo(), "main")
    };
    let workflows = r#"[{"type": "workflows", "parameters": {"workflows": []}}]"#;
    assert!(read(workflows, OPEN).is_err());
    assert!(read("[]", r#"{"protected": true}"#).is_err());
    assert!(read("{}", OPEN).is_err());
    let gh = FakeGitHub::fake();
    gh.transport().status(&format!("{RULES}main"), 403, &[]);
    assert_eq!(
        gh.required_checks(&repo(), "main").unwrap_err(),
        Error::Forbidden
    );
}

#[test]
fn commit_statuses_say_passed_waiting_or_red() {
    let gh = FakeGitHub::fake();
    let sha = "4".repeat(40);
    gh.transport().ok(
        &format!("repos/octo/hello/commits/{sha}/status"),
        r#"{"state": "failure", "statuses": [
            {"context": "gate", "state": "failure"}, {"context": "ci", "state": "success"},
            {"context": "slow", "state": "pending"}, {"context": "odd", "state": "error"}]}"#,
        None,
    );
    let named = |name: &str, state| (name.to_string(), state);
    assert_eq!(
        gh.commit_statuses(&repo(), &sha).unwrap(),
        vec![
            named("gate", RunState::Failed),
            named("ci", RunState::Passed),
            named("slow", RunState::Pending),
            named("odd", RunState::Failed),
        ]
    );
    assert!(gh.commit_statuses(&repo(), "main").is_err());
}
