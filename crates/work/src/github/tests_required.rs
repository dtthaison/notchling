use super::fake::FakeGitHub;
use super::{Error, GitHub, Repo, Required, Response, RunState};

const RULES: &str = "repos/octo/hello/rules/branches/";
const BRANCHES: &str = "repos/octo/hello/branches/";
const OPEN: &str = r#"{"protected": false}"#;
const OLDER: &str = r#"{"protected": true, "protection": {"required_status_checks":
    {"contexts": ["unit", "lint"], "enforcement_level": "everyone"}}}"#;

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

fn found(names: &[&str], complete: bool) -> Required {
    Required {
        names: names.iter().map(|name| name.to_string()).collect(),
        complete,
    }
}

fn read(rules: &str, branch: &str) -> Required {
    let gh = FakeGitHub::fake();
    gh.transport().ok(&format!("{RULES}main"), rules, None).ok(
        &format!("{BRANCHES}main"),
        branch,
        None,
    );
    gh.required_checks(&repo(), "main").unwrap()
}

#[test]
fn the_rules_and_the_older_protection_are_read_together() {
    let names = read(&needs(&["unit", "deny"]), OLDER);
    assert_eq!(names, found(&["deny", "lint", "unit"], true));
}

#[test]
fn a_branch_nothing_protects_requires_nothing_and_its_slash_is_escaped() {
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok(&format!("{RULES}release%2F2"), "[]", None)
        .ok(&format!("{BRANCHES}release%2F2"), OPEN, None);
    let names = gh.required_checks(&repo(), "release/2").unwrap();
    assert_eq!(names, found(&[], true));
    assert!(gh.required_checks(&repo(), "").is_err());
}

#[test]
fn every_page_of_the_rules_is_read_and_a_page_that_cannot_be_keeps_the_others() {
    let next = "<https://api.github.com/x?page=2>; rel=\"next\"";
    let main = format!("{RULES}main");
    let second = format!("{main}?per_page=100&page=2");
    let two = |page: &str| {
        let gh = FakeGitHub::fake();
        let first = Response::new(200, &[("link", next)], &needs(&["unit"]));
        gh.transport()
            .respond(&main, first)
            .ok(&second, page, None)
            .ok(&format!("{BRANCHES}main"), OPEN, None);
        gh.required_checks(&repo(), "main").unwrap()
    };
    assert_eq!(two(&needs(&["deny"])), found(&["deny", "unit"], true));
    assert_eq!(two("{}"), found(&["unit"], false));
}

#[test]
fn a_rule_that_names_no_check_keeps_the_names_and_says_the_list_is_not_whole() {
    for kind in ["code_scanning", "code_quality", "workflows"] {
        let named = needs(&["ci"]);
        let rules = format!(
            r#"[{{"type": "{kind}", "parameters": {{}}}}, {}"#,
            &named[1..]
        );
        assert_eq!(read(&rules, OLDER), found(&["ci", "lint", "unit"], false));
    }
}

#[test]
fn what_github_does_not_show_leaves_the_list_open_and_the_rest_is_still_read() {
    let hidden = r#"{"protected": true}"#;
    assert_eq!(read(&needs(&["ci"]), hidden), found(&["ci"], false));
    assert_eq!(read("{}", OLDER), found(&["lint", "unit"], false));
    let gh = FakeGitHub::fake();
    gh.transport().status(&format!("{RULES}main"), 403, &[]).ok(
        &format!("{BRANCHES}main"),
        OLDER,
        None,
    );
    let names = gh.required_checks(&repo(), "main").unwrap();
    assert_eq!(names, found(&["lint", "unit"], false));
    let gh = FakeGitHub::fake();
    gh.transport()
        .ok(&format!("{RULES}main"), &needs(&["ci"]), None)
        .status(&format!("{BRANCHES}main"), 404, &[]);
    let names = gh.required_checks(&repo(), "main").unwrap();
    assert_eq!(names, found(&["ci"], false));
}

const NOT_ON_PLAN: &str = r#"{"message": "Upgrade to GitHub Pro or make this repository public to enable this feature.", "status": "403"}"#;

#[test]
fn rules_the_plan_does_not_offer_leave_a_branch_that_is_not_protected_whole() {
    let read = |refusal: &str, branch: &str| {
        let gh = FakeGitHub::fake();
        gh.transport()
            .respond(&format!("{RULES}main"), Response::new(403, &[], refusal))
            .ok(&format!("{BRANCHES}main"), branch, None);
        gh.required_checks(&repo(), "main").unwrap()
    };
    assert_eq!(read(NOT_ON_PLAN, OPEN), found(&[], true));
    for unsaid in [r#"{"protected": true}"#, "{}"] {
        assert_eq!(read(NOT_ON_PLAN, unsaid), found(&[], false), "{unsaid}");
    }
    let other = r#"{"message": "Resource not accessible by integration"}"#;
    assert_eq!(read(other, OPEN), found(&[], false));
}

#[test]
fn an_error_that_passes_is_an_error_and_not_a_short_list() {
    for (rules, branches) in [(502, 200), (200, 502), (429, 200)] {
        let gh = FakeGitHub::fake();
        let answer = |status, body: &str| Response::new(status, &[], body);
        gh.transport()
            .respond(&format!("{RULES}main"), answer(rules, "[]"))
            .respond(&format!("{BRANCHES}main"), answer(branches, OPEN));
        let error: Error = gh.required_checks(&repo(), "main").unwrap_err();
        assert!(super::passes(&error), "{error:?}");
    }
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
