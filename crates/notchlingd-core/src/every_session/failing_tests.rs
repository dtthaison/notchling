use super::removing_tests::{index, kept_over, now_ms, rewritten};
use super::*;
use crate::agy_ops::tests::{rig, Rig, ROW};

const WHY: &str = "Out of quota.";

fn failing(r: &Rig) -> (EverySession, Arc<TurnFailures>) {
    let every = kept_over(r);
    let failures = Arc::new(TurnFailures::default());
    every.attach_failures(failures.clone());
    (every, failures)
}

fn told(every: &EverySession, later: i64) -> (Option<String>, bool) {
    let now = now_ms() + later * 60_000;
    let rows = every.values(now);
    let row = rows.iter().find(|row| row["id"] == ROW).expect("a row");
    let phone = every.rows(now);
    let phone = phone.iter().find(|row| row.id == ROW).expect("a row");
    assert_eq!(row["turnFailed"].as_str(), phone.turn_failed.as_deref());
    (phone.turn_failed.clone(), row["wentOn"] == json!(true))
}

fn failed() -> (Option<String>, bool) {
    (Some(WHY.to_owned()), false)
}

#[test]
fn a_rewritten_index_keeps_the_reason_and_a_later_turn_ends_it() {
    let r = rig(true);
    let (every, failures) = failing(&r);
    assert_eq!(told(&every, 0), (None, false));
    failures.failed(ROW, WHY, now_ms());
    index(&r, "step_count = 5");
    assert_eq!(told(&every, 1), failed(), "its own steps come late");
    rewritten(&r, "5");
    assert_eq!(told(&every, 2), failed());
    rewritten(&r, "NULL");
    assert_eq!(told(&every, 3), failed(), "no count to compare");
    rewritten(&r, "7");
    assert_eq!(told(&every, 4), (None, true));
    failures.started(ROW);
    assert_eq!(told(&every, 5), (None, false));
}

#[test]
fn a_later_turn_is_seen_though_nobody_listed_the_sessions_before_it() {
    let r = rig(true);
    let (every, failures) = failing(&r);
    failures.failed(ROW, WHY, now_ms());
    index(&r, "step_count = 5");
    every.settle_failures(now_ms() + 8_000);
    rewritten(&r, "7");
    assert_eq!(told(&every, 1), (None, true));
}

#[test]
fn its_own_steps_written_after_the_first_list_are_not_a_later_turn() {
    let r = rig(true);
    let (every, failures) = failing(&r);
    failures.failed(ROW, WHY, now_ms());
    index(&r, "step_count = 5");
    assert_eq!(told(&every, 0), failed());
    index(&r, "step_count = 6");
    every.settle_failures(now_ms() + 8_000);
    rewritten(&r, "6");
    assert_eq!(told(&every, 1), failed());
}
