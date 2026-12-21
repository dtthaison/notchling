use super::fake::{host, repo, Script, C};
use crate::delivery::train::checks::{CheckRun, CheckState};
use crate::delivery::train::host::{Host, HostError, Reran};
use serde_json::{json, Value};

fn run(id: u64, name: &str, status: &str, conclusion: Value, run_id: u64) -> Value {
    json!({
        "id": id, "name": name, "status": status, "conclusion": conclusion,
        "details_url": format!("https://github.com/o/n/actions/runs/{run_id}/job/{id}"),
        "completed_at": "2026-12-06T10:00:00Z",
    })
}

fn timed(mut row: Value, started: &str, completed: Value) -> Value {
    row["started_at"] = json!(started);
    row["completed_at"] = completed;
    row
}

fn runs_route(script: &Script, rows: Vec<Value>) {
    let tail = format!("/commits/{C}/check-runs");
    script.on(
        "GET",
        &tail,
        200,
        json!({"total_count": rows.len(), "check_runs": rows}),
    );
}

fn statuses_route(script: &Script, rows: Value) {
    script.on("GET", &format!("/commits/{C}/statuses"), 200, rows);
}

fn names(runs: &[CheckRun]) -> Vec<(String, CheckState, u32)> {
    runs.iter()
        .map(|r| (r.name.clone(), r.state, r.attempt))
        .collect()
}

#[test]
fn checks_reads_the_train_branch_commit_one_row_per_check_name() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "guard", "completed", json!("success"), 10),
            run(2, "rust-test", "completed", json!("failure"), 10),
            run(5, "rust-test", "completed", json!("success"), 10),
            run(3, "rust-clippy", "in_progress", Value::Null, 10),
            run(4, "node-builds", "queued", Value::Null, 10),
            run(6, "phone-test", "completed", json!("cancelled"), 10),
            run(7, "deny", "completed", json!("skipped"), 10),
        ],
    );
    statuses_route(
        &script,
        json!([
            {"context": "legacy", "state": "success", "updated_at": "2026-12-06T11:00:00Z"},
            {"context": "legacy", "state": "failure", "updated_at": "2026-12-06T09:00:00Z"},
            {"context": "slow", "state": "pending", "updated_at": "2026-12-06T09:00:00Z"},
        ]),
    );
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(
        names(&seen),
        vec![
            ("deny".into(), CheckState::Success, 1),
            ("guard".into(), CheckState::Success, 1),
            ("legacy".into(), CheckState::Success, 1),
            ("node-builds".into(), CheckState::Queued, 1),
            ("phone-test".into(), CheckState::Cancelled, 1),
            ("rust-clippy".into(), CheckState::Running, 1),
            ("rust-test".into(), CheckState::Success, 2),
            ("slow".into(), CheckState::Running, 1),
        ]
    );
    assert!(script.repo_calls().contains(&(
        "GET".to_string(),
        format!("/commits/{C}/check-runs?filter=all&per_page=100&page=1")
    )));
}

#[test]
fn the_same_job_name_in_two_workflows_is_not_an_attempt() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("success"), 10),
            run(2, "build", "completed", json!("success"), 11),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert!(seen.iter().all(|r| r.attempt == 1));
}

#[test]
fn checks_refuses_a_commit_that_is_not_an_id() {
    let script = Script::new();
    let err = host(&script).checks(&repo(), "train/main/1").unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
}

#[test]
fn rerun_asks_for_the_failed_jobs_once_per_run() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "rust-test", "completed", json!("failure"), 10),
            run(2, "rust-clippy", "completed", json!("failure"), 10),
            run(3, "node-builds", "completed", json!("failure"), 11),
        ],
    );
    script.on("POST", "/actions/runs/", 201, json!({}));
    host(&script)
        .rerun(
            &repo(),
            C,
            &[
                "rust-test".into(),
                "rust-clippy".into(),
                "node-builds".into(),
            ],
        )
        .unwrap();
    let posts: Vec<String> = script
        .repo_calls()
        .into_iter()
        .filter(|(m, _)| m == "POST")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(
        posts,
        vec![
            "/actions/runs/10/rerun-failed-jobs",
            "/actions/runs/11/rerun-failed-jobs"
        ]
    );
}

fn posts(script: &Script) -> Vec<String> {
    script
        .repo_calls()
        .into_iter()
        .filter(|(m, _)| m == "POST")
        .map(|(_, tail)| tail)
        .collect()
}

#[test]
fn rerun_without_a_failed_run_to_ask_for_says_so_and_asks_for_nothing() {
    let script = Script::new();
    runs_route(
        &script,
        vec![run(1, "rust-test", "completed", json!("success"), 10)],
    );
    let got = host(&script)
        .rerun(&repo(), C, &["rust-test".into()])
        .unwrap();
    assert_eq!(got, Reran::Nothing(vec!["rust-test".into()]));
    assert!(posts(&script).is_empty());
}

#[test]
fn rerun_names_what_fails_only_outside_actions_and_then_asks_for_nothing() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "rust-test", "completed", json!("failure"), 10),
            outside_actions(2, "preview", "failure"),
        ],
    );
    script.on("POST", "/actions/runs/", 201, json!({}));
    let names = ["rust-test".into(), "preview".into(), "legacy".into()];
    let got = host(&script).rerun(&repo(), C, &names).unwrap();
    assert_eq!(got, Reran::Nothing(vec!["preview".into(), "legacy".into()]));
    assert!(posts(&script).is_empty());
}

#[test]
fn rerun_of_a_name_that_was_already_rerun_is_started_and_asks_for_nothing() {
    for (conclusion, status) in [
        (Value::Null, "in_progress"),
        (json!("success"), "completed"),
        (json!("failure"), "completed"),
    ] {
        let script = Script::new();
        runs_route(
            &script,
            vec![
                run(1, "build", "completed", json!("failure"), 10),
                run(2, "build", "completed", json!("failure"), 11),
                run(3, "build", status, conclusion, 10),
            ],
        );
        script.on("POST", "/actions/runs/", 201, json!({}));
        let got = host(&script).rerun(&repo(), C, &["build".into()]).unwrap();
        assert_eq!(got, Reran::Started, "{status}");
        assert!(posts(&script).is_empty(), "{status}");
    }
}

#[test]
fn rerun_also_asks_for_a_run_whose_row_was_cancelled() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("cancelled"), 11),
            run(3, "lint", "completed", json!("cancelled"), 12),
        ],
    );
    script.on("POST", "/actions/runs/", 201, json!({}));
    let got = host(&script)
        .rerun(&repo(), C, &["build".into(), "lint".into()])
        .unwrap();
    assert_eq!(got, Reran::Started);
    assert_eq!(
        posts(&script),
        vec![
            "/actions/runs/10/rerun-failed-jobs",
            "/actions/runs/11/rerun-failed-jobs",
            "/actions/runs/12/rerun-failed-jobs",
        ]
    );
}

#[test]
fn diagnose_names_a_check_that_failed_then_passed_with_both_links() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "rust-test", "completed", json!("failure"), 10),
            run(4, "rust-test", "completed", json!("success"), 10),
            run(2, "rust-clippy", "completed", json!("failure"), 10),
            run(5, "rust-clippy", "completed", json!("failure"), 10),
        ],
    );
    let flaky = host(&script)
        .diagnose(&repo(), C, &["rust-test".into(), "rust-clippy".into()])
        .unwrap();
    assert_eq!(flaky.len(), 1);
    assert_eq!(flaky[0].check, "rust-test");
    assert_eq!(
        flaky[0].evidence,
        vec![
            "https://github.com/o/n/actions/runs/10/job/1",
            "https://github.com/o/n/actions/runs/10/job/4"
        ]
    );
}

#[test]
fn a_failing_run_is_not_hidden_by_another_runs_higher_attempt() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("failure"), 11),
            run(3, "build", "completed", json!("success"), 10),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    let top = seen.iter().max_by_key(|r| r.attempt).unwrap();
    assert_eq!(top.state, CheckState::Failure);
}

#[test]
fn rerun_picks_the_failed_run_when_another_run_with_the_same_check_name_passed() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("success"), 11),
        ],
    );
    script.on(
        "POST",
        "/actions/runs/10/rerun-failed-jobs",
        201,
        Value::Null,
    );
    host(&script)
        .rerun(&repo(), C, &["build".to_string()])
        .unwrap();
    let posts: Vec<String> = script
        .repo_calls()
        .into_iter()
        .filter(|(m, _)| m == "POST")
        .map(|(_, t)| t)
        .collect();
    assert_eq!(
        posts,
        vec!["/actions/runs/10/rerun-failed-jobs".to_string()]
    );
}

#[test]
fn more_check_runs_than_are_read_is_unavailable_not_silently_cut() {
    let script = Script::new();
    let rows: Vec<Value> = (1..=100)
        .map(|i| run(i, "guard", "completed", json!("success"), 10))
        .collect();
    runs_route(&script, rows);
    statuses_route(&script, json!([]));
    assert!(matches!(
        host(&script).checks(&repo(), C),
        Err(HostError::Unavailable(_))
    ));
}

fn retried_green(seen: &[CheckRun], retried: &[String]) -> crate::delivery::train::checks::Checks {
    crate::delivery::train::checks::judge(&["build".to_string()], seen, 0, 30, retried)
}

#[test]
fn a_failing_run_of_a_shared_check_name_keeps_its_own_attempt_so_a_retry_waits() {
    use crate::delivery::train::checks::Checks;
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("success"), 11),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert!(seen.iter().all(|r| r.attempt == 1), "{seen:?}");
    assert_eq!(
        retried_green(&seen, &[]),
        Checks::Failed(vec!["build".into()])
    );
    assert_eq!(
        retried_green(&seen, &["build".to_string()]),
        Checks::Pending
    );
}

#[test]
fn a_rerun_of_one_workflow_turns_the_shared_check_name_green_once_it_passes() {
    use crate::delivery::train::checks::Checks;
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("success"), 11),
            run(3, "build", "in_progress", Value::Null, 10),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(
        retried_green(&seen, &["build".to_string()]),
        Checks::Pending
    );
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("success"), 11),
            run(3, "build", "completed", json!("success"), 10),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(retried_green(&seen, &["build".to_string()]), Checks::Green);
}

fn judged(rows: Vec<Value>, retried: &[String]) -> crate::delivery::train::checks::Checks {
    let script = Script::new();
    runs_route(&script, rows);
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    retried_green(&seen, retried)
}

#[test]
fn a_second_attempt_failure_in_one_workflow_is_not_hidden_by_a_first_attempt_in_another() {
    use crate::delivery::train::checks::Checks;
    let got = judged(
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            run(2, "build", "completed", json!("failure"), 11),
            run(3, "build", "completed", json!("failure"), 11),
        ],
        &["build".to_string()],
    );
    assert_eq!(got, Checks::Failed(vec!["build".into()]));
}

#[test]
fn a_first_attempt_failure_in_another_workflow_counts_once_the_retried_one_passed() {
    use crate::delivery::train::checks::Checks;
    let got = judged(
        vec![
            timed(
                run(1, "build", "completed", json!("failure"), 10),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:02:00Z"),
            ),
            timed(
                run(2, "build", "completed", json!("failure"), 11),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:09:00Z"),
            ),
            timed(
                run(3, "build", "completed", json!("success"), 10),
                "2026-12-06T10:03:00Z",
                json!("2026-12-06T10:05:00Z"),
            ),
        ],
        &["build".to_string()],
    );
    assert_eq!(got, Checks::Failed(vec!["build".into()]));
}

fn both_failed_first(more: Vec<Value>) -> Vec<Value> {
    let mut rows = vec![
        timed(
            run(1, "build", "completed", json!("failure"), 10),
            "2026-12-06T10:00:00Z",
            json!("2026-12-06T10:02:00Z"),
        ),
        timed(
            run(2, "build", "completed", json!("failure"), 11),
            "2026-12-06T10:00:00Z",
            json!("2026-12-06T10:02:30Z"),
        ),
    ];
    rows.extend(more);
    rows
}

fn second(id: u64, status: &str, conclusion: Value, run_id: u64) -> Value {
    let done = match status {
        "completed" => json!("2026-12-06T10:08:00Z"),
        _ => Value::Null,
    };
    timed(
        run(id, "build", status, conclusion, run_id),
        "2026-12-06T10:03:00Z",
        done,
    )
}

#[test]
fn a_rerun_workflow_that_has_no_second_row_yet_keeps_the_shared_check_name_pending() {
    use crate::delivery::train::checks::Checks;
    let retried = ["build".to_string()];
    for first in [
        second(3, "queued", Value::Null, 10),
        second(3, "in_progress", Value::Null, 10),
    ] {
        let got = judged(both_failed_first(vec![first.clone()]), &retried);
        assert_eq!(got, Checks::Pending, "{first}");
    }
    let passed = both_failed_first(vec![
        second(3, "completed", json!("success"), 10),
        second(4, "completed", json!("success"), 11),
    ]);
    assert_eq!(judged(passed, &retried), Checks::Green);
    let failed = both_failed_first(vec![
        second(3, "completed", json!("success"), 10),
        second(4, "completed", json!("failure"), 11),
    ]);
    assert_eq!(
        judged(failed, &retried),
        Checks::Failed(vec!["build".into()])
    );
    let failed_early = both_failed_first(vec![second(3, "completed", json!("failure"), 10)]);
    assert_eq!(
        judged(failed_early, &retried),
        Checks::Failed(vec!["build".into()])
    );
}

#[test]
fn a_run_the_rerun_left_out_is_final_once_the_rerun_has_finished() {
    use crate::delivery::train::checks::Checks;
    let retried = ["build".to_string()];
    let failed = Checks::Failed(vec!["build".into()]);
    let over = both_failed_first(vec![second(3, "completed", json!("success"), 10)]);
    assert_eq!(judged(over, &retried), failed);
    let cancelled = |more: Value| {
        vec![
            timed(
                run(1, "build", "completed", json!("failure"), 10),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:02:00Z"),
            ),
            timed(
                run(2, "build", "completed", json!("cancelled"), 11),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:02:30Z"),
            ),
            more,
        ]
    };
    let running = cancelled(second(3, "in_progress", Value::Null, 10));
    assert_eq!(judged(running, &retried), Checks::Pending);
    let done = cancelled(second(3, "completed", json!("success"), 10));
    assert_eq!(judged(done, &retried), failed);
}

#[test]
fn a_failure_in_the_same_second_the_rerun_started_is_final() {
    use crate::delivery::train::checks::Checks;
    let got = judged(
        vec![
            timed(
                run(1, "build", "completed", json!("failure"), 10),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:02:00Z"),
            ),
            timed(
                run(2, "build", "completed", json!("failure"), 11),
                "2026-12-06T10:00:00Z",
                json!("2026-12-06T10:03:00Z"),
            ),
            second(3, "in_progress", Value::Null, 10),
        ],
        &["build".to_string()],
    );
    assert_eq!(got, Checks::Failed(vec!["build".into()]));
}

#[test]
fn a_row_without_a_time_to_place_it_is_a_failure_not_a_wait() {
    use crate::delivery::train::checks::Checks;
    let retried = ["build".to_string()];
    let failed = Checks::Failed(vec!["build".into()]);
    let mut started_unknown = run(3, "build", "in_progress", Value::Null, 10);
    started_unknown["completed_at"] = Value::Null;
    let got = judged(both_failed_first(vec![started_unknown]), &retried);
    assert_eq!(got, failed);
    let finished_unknown = vec![
        timed(
            run(1, "build", "completed", json!("failure"), 10),
            "2026-12-06T10:00:00Z",
            json!("2026-12-06T10:02:00Z"),
        ),
        timed(
            run(2, "build", "completed", json!("failure"), 11),
            "2026-12-06T10:00:00Z",
            Value::Null,
        ),
        second(3, "in_progress", Value::Null, 10),
    ];
    assert_eq!(judged(finished_unknown, &retried), failed);
}

fn outside_actions(id: u64, name: &str, conclusion: &str) -> Value {
    let mut row = run(id, name, "completed", json!(conclusion), 0);
    row["details_url"] = json!(format!("https://ci.example.com/builds/{id}"));
    row
}

#[test]
fn rows_from_outside_actions_are_never_a_second_attempt() {
    use crate::delivery::train::checks::Checks;
    let script = Script::new();
    runs_route(
        &script,
        vec![
            outside_actions(1, "build", "success"),
            outside_actions(2, "build", "success"),
            run(3, "build", "completed", json!("failure"), 11),
        ],
    );
    statuses_route(&script, json!([]));
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(names(&seen), vec![("build".into(), CheckState::Failure, 1)]);
    assert_eq!(
        retried_green(&seen, &["build".to_string()]),
        Checks::Pending
    );
}

#[test]
fn a_failure_outside_actions_is_final_once_the_names_rerun_has_started() {
    use crate::delivery::train::checks::Checks;
    let retried = ["build".to_string()];
    let before = vec![
        outside_actions(1, "build", "failure"),
        run(2, "build", "completed", json!("failure"), 10),
    ];
    assert_eq!(judged(before.clone(), &retried), Checks::Pending);
    let mut after = before;
    after.push(second(3, "completed", json!("success"), 10));
    assert_eq!(
        judged(after, &retried),
        Checks::Failed(vec!["build".into()])
    );
    let script = Script::new();
    runs_route(
        &script,
        vec![
            run(1, "build", "completed", json!("failure"), 10),
            second(2, "completed", json!("success"), 10),
        ],
    );
    statuses_route(
        &script,
        json!([{"context": "build", "state": "failure", "updated_at": "2026-12-06T09:00:00Z"}]),
    );
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(
        retried_green(&seen, &retried),
        Checks::Failed(vec!["build".into()])
    );
}

#[test]
fn a_status_sharing_a_check_name_is_one_more_source_of_that_name() {
    use crate::delivery::train::checks::Checks;
    let script = Script::new();
    runs_route(
        &script,
        vec![run(1, "build", "completed", json!("success"), 10)],
    );
    statuses_route(
        &script,
        json!([{"context": "build", "state": "failure", "updated_at": "2026-12-06T09:00:00Z"}]),
    );
    let seen = host(&script).checks(&repo(), C).unwrap();
    assert_eq!(names(&seen), vec![("build".into(), CheckState::Failure, 1)]);
    assert_eq!(
        retried_green(&seen, &[]),
        Checks::Failed(vec!["build".into()])
    );
}

fn app_run(id: u64, name: &str, app: u64, conclusion: &str) -> Value {
    let mut row = run(id, name, "completed", json!(conclusion), 10);
    row["app"] = json!({"id": app});
    row
}

#[test]
fn a_check_counts_only_when_it_is_the_named_one_from_the_given_app_and_succeeded() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            app_run(1, "repro", 77, "success"),
            app_run(2, "repro", 99, "failure"),
            app_run(3, "other", 77, "success"),
        ],
    );
    let h = host(&script);
    assert_eq!(h.check_by_app(&repo(), C, "repro", 77), Some(true));
    assert_eq!(h.check_by_app(&repo(), C, "repro", 99), Some(false));
    assert_eq!(h.check_by_app(&repo(), C, "repro", 5), Some(false));
    assert_eq!(h.check_by_app(&repo(), C, "missing", 77), Some(false));
}

#[test]
fn the_latest_run_of_the_apps_check_decides() {
    let script = Script::new();
    runs_route(
        &script,
        vec![
            app_run(1, "repro", 77, "success"),
            app_run(2, "repro", 77, "failure"),
        ],
    );
    assert_eq!(
        host(&script).check_by_app(&repo(), C, "repro", 77),
        Some(false)
    );
}
