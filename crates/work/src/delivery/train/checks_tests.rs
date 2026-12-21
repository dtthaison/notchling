use super::checks::{judge, CheckRun, CheckState, Checks};

const TIMEOUT: u32 = 90;

fn run(name: &str, state: CheckState, attempt: u32) -> CheckRun {
    CheckRun {
        name: name.to_string(),
        state,
        attempt,
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_string()).collect()
}

#[test]
fn no_required_checks_fails_closed() {
    let seen = [run("unit", CheckState::Success, 1)];
    assert_eq!(
        judge(&[], &seen, 0, TIMEOUT, &[]),
        Checks::Failed(names(&["no required checks"]))
    );
}

#[test]
fn every_required_check_green_is_green() {
    let seen = [
        run("unit", CheckState::Success, 1),
        run("lint", CheckState::Success, 1),
        run("extra", CheckState::Failure, 1),
    ];
    assert_eq!(
        judge(&names(&["unit", "lint"]), &seen, 10, TIMEOUT, &[]),
        Checks::Green
    );
}

#[test]
fn a_missing_check_is_pending() {
    let seen = [run("unit", CheckState::Success, 1)];
    assert_eq!(
        judge(&names(&["unit", "lint"]), &seen, 10, TIMEOUT, &[]),
        Checks::Pending
    );
}

#[test]
fn queued_and_running_checks_are_pending() {
    let seen = [
        run("unit", CheckState::Queued, 1),
        run("lint", CheckState::Running, 1),
    ];
    assert_eq!(
        judge(&names(&["unit", "lint"]), &seen, 10, TIMEOUT, &[]),
        Checks::Pending
    );
}

#[test]
fn a_failure_is_reported_at_once_with_sorted_names() {
    let seen = [
        run("unit", CheckState::Failure, 1),
        run("lint", CheckState::Running, 1),
        run("build", CheckState::Failure, 1),
    ];
    assert_eq!(
        judge(
            &names(&["unit", "lint", "build", "docs"]),
            &seen,
            0,
            TIMEOUT,
            &[]
        ),
        Checks::Failed(names(&["build", "unit"]))
    );
}

#[test]
fn a_cancelled_check_counts_as_failed() {
    let seen = [run("unit", CheckState::Cancelled, 1)];
    assert_eq!(
        judge(&names(&["unit"]), &seen, 0, TIMEOUT, &[]),
        Checks::Failed(names(&["unit"]))
    );
}

#[test]
fn the_timeout_lists_what_is_missing_or_not_green() {
    let seen = [
        run("a", CheckState::Success, 1),
        run("c", CheckState::Running, 1),
    ];
    let required = names(&["b", "a", "c"]);
    let limit = u64::from(TIMEOUT) * 60;
    assert_eq!(
        judge(&required, &seen, limit, TIMEOUT, &[]),
        Checks::TimedOut(names(&["b", "c"]))
    );
    assert_eq!(
        judge(&required, &seen, limit - 1, TIMEOUT, &[]),
        Checks::Pending
    );
}

#[test]
fn a_failure_beats_the_timeout() {
    let seen = [run("unit", CheckState::Failure, 1)];
    assert_eq!(
        judge(&names(&["unit", "lint"]), &seen, 999_999, TIMEOUT, &[]),
        Checks::Failed(names(&["unit"]))
    );
}

#[test]
fn a_retried_check_with_a_first_attempt_is_stale() {
    let retried = names(&["unit"]);
    let stale = [run("unit", CheckState::Failure, 1)];
    assert_eq!(
        judge(&names(&["unit"]), &stale, 10, TIMEOUT, &retried),
        Checks::Pending
    );
    let limit = u64::from(TIMEOUT) * 60;
    assert_eq!(
        judge(&names(&["unit"]), &stale, limit, TIMEOUT, &retried),
        Checks::TimedOut(names(&["unit"]))
    );
}

#[test]
fn a_retried_check_with_a_second_attempt_counts() {
    let retried = names(&["unit"]);
    let passed = [
        run("unit", CheckState::Failure, 1),
        run("unit", CheckState::Success, 2),
    ];
    assert_eq!(
        judge(&names(&["unit"]), &passed, 10, TIMEOUT, &retried),
        Checks::Green
    );
    let failed = [
        run("unit", CheckState::Failure, 1),
        run("unit", CheckState::Failure, 2),
    ];
    assert_eq!(
        judge(&names(&["unit"]), &failed, 10, TIMEOUT, &retried),
        Checks::Failed(names(&["unit"]))
    );
}

#[test]
fn the_highest_attempt_wins() {
    let rerun_passed = [
        run("unit", CheckState::Success, 2),
        run("unit", CheckState::Failure, 1),
    ];
    assert_eq!(
        judge(&names(&["unit"]), &rerun_passed, 0, TIMEOUT, &[]),
        Checks::Green
    );
    let rerun_failed = [
        run("unit", CheckState::Success, 1),
        run("unit", CheckState::Failure, 2),
    ];
    assert_eq!(
        judge(&names(&["unit"]), &rerun_failed, 0, TIMEOUT, &[]),
        Checks::Failed(names(&["unit"]))
    );
}

#[test]
fn a_tie_on_the_attempt_takes_the_worse_state() {
    let seen = [
        run("unit", CheckState::Success, 1),
        run("unit", CheckState::Failure, 1),
    ];
    assert_eq!(
        judge(&names(&["unit"]), &seen, 0, TIMEOUT, &[]),
        Checks::Failed(names(&["unit"]))
    );
}

#[test]
fn a_zero_timeout_times_out_at_once() {
    assert_eq!(
        judge(&names(&["unit"]), &[], 0, 0, &[]),
        Checks::TimedOut(names(&["unit"]))
    );
}
