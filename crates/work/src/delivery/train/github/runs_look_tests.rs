use super::fake::{host, repo, Script, C};
use crate::delivery::train::checks::CheckState;
use crate::delivery::train::host::{Host, Reran};
use crate::delivery::train::landed::Look;
use crate::github::timestamp;
use serde_json::{json, Value};
use std::sync::Arc;

const BRANCH: u64 = 10;
const MAIN: u64 = 11;
const DONE: &str = "2026-12-06T10:00:00Z";

fn row(id: u64, name: &str, conclusion: &str, run: u64) -> Value {
    json!({
        "id": id, "name": name, "status": "completed", "conclusion": conclusion,
        "details_url": format!("https://github.com/o/n/actions/runs/{run}/job/{id}"),
        "completed_at": DONE,
    })
}

fn going(id: u64, name: &str, run: u64) -> Value {
    let mut row = row(id, name, "", run);
    row["status"] = json!("in_progress");
    row["conclusion"] = Value::Null;
    row["completed_at"] = Value::Null;
    row
}

fn commit(rows: Vec<Value>, statuses: Value) -> Arc<Script> {
    let script = Script::new();
    let checks = json!({"total_count": rows.len(), "check_runs": rows});
    script.on("GET", &format!("/commits/{C}/check-runs"), 200, checks);
    script.on("GET", &format!("/commits/{C}/statuses"), 200, statuses);
    script
}

fn ended(script: &Script, run: u64, conclusion: Value) {
    let tail = format!("/actions/runs/{run}");
    script.on("GET", &tail, 200, json!({"conclusion": conclusion}));
}

fn look(script: &Arc<Script>, mark: u64, names: &[&str]) -> Look {
    let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    host(script).look(&repo(), C, mark, &names).unwrap()
}

fn states(look: &Look) -> Vec<(&str, CheckState)> {
    look.runs
        .iter()
        .map(|run| (run.name.as_str(), run.state))
        .collect()
}

fn asked(script: &Script, method: &str) -> Vec<String> {
    script
        .repo_calls()
        .into_iter()
        .filter(|(m, tail)| m == method && tail.starts_with("/actions/"))
        .map(|(_, tail)| tail)
        .collect()
}

#[test]
fn only_checks_that_started_after_the_landing_count() {
    let script = commit(
        vec![
            row(1, "rust-test", "failure", BRANCH),
            row(2, "rust-test", "success", BRANCH),
            row(3, "rust-test", "failure", MAIN),
        ],
        json!([]),
    );
    ended(&script, MAIN, json!("failure"));
    let seen = look(&script, 2, &["rust-test"]);
    assert_eq!(states(&seen), [("rust-test", CheckState::Failure)]);
    assert_eq!(seen.runs[0].attempt, 1);
    assert!(seen.again.contains("rust-test"));
    assert_eq!(seen.last_id, 3);
    assert_eq!(Some(seen.last_done), timestamp(DONE).ok());

    let later = look(&script, 3, &["rust-test"]);
    assert!(later.runs.is_empty() && later.again.is_empty());
    assert_eq!(later.last_id, 3);
}

#[test]
fn a_failure_in_a_run_that_was_cancelled_is_no_failure() {
    let script = commit(
        vec![
            row(3, "rust-matrix (macos-latest)", "cancelled", MAIN),
            row(4, "rust-test", "failure", MAIN),
            row(5, "guard", "failure", 12),
            row(6, "other", "failure", 13),
        ],
        json!([]),
    );
    ended(&script, MAIN, json!("cancelled"));
    ended(&script, 12, json!("failure"));
    let seen = look(&script, 0, &["rust-test", "guard"]);
    assert_eq!(
        states(&seen),
        [
            ("guard", CheckState::Failure),
            ("other", CheckState::Failure),
            ("rust-matrix (macos-latest)", CheckState::Cancelled),
            ("rust-test", CheckState::Cancelled),
        ]
    );
    assert_eq!(
        asked(&script, "GET"),
        ["/actions/runs/11", "/actions/runs/12"],
        "nobody wants to know about the other check"
    );
}

#[test]
fn checks_that_pass_cost_no_further_question() {
    let script = commit(vec![row(3, "rust-test", "success", MAIN)], json!([]));
    let seen = look(&script, 0, &["rust-test"]);
    assert_eq!(states(&seen), [("rust-test", CheckState::Success)]);
    assert!(asked(&script, "GET").is_empty());
    assert!(!seen.busy);
}

#[test]
fn a_job_that_still_runs_keeps_the_commit_busy() {
    let half = commit(
        vec![
            row(3, "guard", "success", 12),
            going(4, "rust-matrix (macos-latest)", MAIN),
        ],
        json!([]),
    );
    assert!(look(&half, 0, &["rust-test"]).busy);
    assert!(!look(&half, 4, &["rust-test"]).busy);

    let again = commit(
        vec![
            going(3, "rust-test", MAIN),
            row(4, "rust-test", "success", MAIN),
        ],
        json!([]),
    );
    assert!(
        !look(&again, 0, &["rust-test"]).busy,
        "the newest row counts"
    );

    let mut outside = going(5, "preview", MAIN);
    outside["details_url"] = json!("https://ci.example/5");
    let elsewhere = commit(vec![outside], json!([]));
    assert!(!look(&elsewhere, 0, &["rust-test"]).busy);
}

#[test]
fn a_status_says_when_it_was_posted_and_is_no_new_run() {
    let script = commit(
        vec![row(3, "rust-test", "success", MAIN)],
        json!([{"context": "ci/external", "state": "success", "updated_at": "2026-12-06T09:00:00Z"}]),
    );
    let seen = look(&script, 0, &["ci/external"]);
    assert_eq!(
        states(&seen),
        [
            ("ci/external", CheckState::Success),
            ("rust-test", CheckState::Success)
        ]
    );
    assert!(!seen.again.contains("ci/external"));
    assert_eq!(
        seen.posted.get("ci/external").copied(),
        timestamp("2026-12-06T09:00:00Z").ok()
    );
    assert_eq!(Some(seen.last_done), timestamp(DONE).ok());
}

#[test]
fn a_check_on_main_runs_again_as_often_as_asked_and_the_branch_never_does() {
    let script = commit(
        vec![
            row(1, "rust-test", "failure", BRANCH),
            row(2, "rust-test", "success", BRANCH),
            row(3, "rust-test", "failure", MAIN),
            row(4, "rust-test", "cancelled", MAIN),
        ],
        json!([]),
    );
    script.on("POST", "/actions/runs/", 201, json!({}));
    let names = ["rust-test".to_string()];
    let got = host(&script).rerun(&repo(), C, &names).unwrap();
    assert_eq!(got, Reran::Started);
    assert!(asked(&script, "POST").is_empty(), "it was run again before");

    let got = host(&script).rerun_since(&repo(), C, 2, &names).unwrap();
    assert_eq!(got, Reran::Started);
    assert_eq!(
        asked(&script, "POST"),
        ["/actions/runs/11/rerun-failed-jobs"]
    );
}

#[test]
fn a_check_without_a_run_on_main_cannot_run_again() {
    let script = commit(vec![row(1, "rust-test", "failure", BRANCH)], json!([]));
    let names = ["rust-test".to_string()];
    let got = host(&script).rerun_since(&repo(), C, 1, &names).unwrap();
    assert_eq!(got, Reran::Nothing(names.to_vec()));
    assert!(asked(&script, "POST").is_empty());
}
