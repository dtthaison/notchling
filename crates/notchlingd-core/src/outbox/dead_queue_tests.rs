use super::tests::{env, operation, set_process, user, Env};
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use crate::outbox_postman::{Postman, Verifier};
use crate::outbox_testkit::{IDLE, RUNS, T0};
use notchling_engine::outbox::{
    QueuedVerdict, Row, State, Why, GONE_AFTER_MS, UNSURE_HOLD_MS, VERIFY_LOOK_MS,
};
use serde_json::json;
use std::sync::atomic::Ordering;

const MINUTE: i64 = 60_000;
const START: i64 = 14 * MINUTE;
const LOST: Option<(State, Option<Why>)> = Some((State::Unsure, Some(Why::Lost)));
const DROPPED: Option<(State, Option<Why>)> = Some((State::Unsure, Some(Why::Dropped)));
const IN_QUEUE: Option<(State, Option<Why>)> = Some((State::InQueue, None));

fn queued() -> (Env, String) {
    let e = env();
    let row = e.in_queue("first");
    (e, row.id)
}

fn dies(e: &Env) {
    set_process(e, None);
    e.r.files.set_state(IDLE, "failed");
    e.r.files.statuses.lock().unwrap().remove(IDLE);
}

fn starts_again(e: &Env, at: Option<i64>) {
    set_process(e, Some((200, at.map(|ms| T0 + ms))));
    e.r.files.set_state(IDLE, "working");
    e.r.files.set_status(IDLE, "idle");
}

fn until(e: &Env, p: &mut Postman, (from, to): (i64, i64), done: impl Fn(&Env) -> bool) -> i64 {
    let mut at = from;
    while at <= to {
        p.pass(e.r.at(T0 + at));
        if done(e) {
            return at;
        }
        at = (at + 1_000).max(e.clock());
    }
    panic!("still waiting after {} s", (to - from) / 1_000);
}

fn leaves(e: &Env, p: &mut Postman, id: &str, from: i64) -> i64 {
    until(e, p, (from, from + 2 * MINUTE), |e| e.state(id) != IN_QUEUE)
}

#[test]
fn a_message_queued_in_a_session_that_died_leaves_the_queue_and_the_next_one_goes() {
    let (mut e, first) = queued();
    dies(&e);
    e.restart_notchling();
    e.r.at(T0 + START);
    let second = e.r.send("job-idle", "second");
    let mut p = e.postmen.postman(IDLE);
    let left = leaves(&e, &mut p, &first, START);
    assert_eq!(left, START + VERIFY_LOOK_MS);
    assert_eq!(e.state(&first), LOST);
    until(&e, &mut p, (left, left + 3 * MINUTE), |e| {
        e.state(&second.id)
            .is_none_or(|(state, _)| state != State::Queued)
    });
    assert!(e.r.typed().contains("second"));
    assert_eq!(e.state(&first), LOST, "it keeps its buttons");
    assert_eq!(e.r.typed().matches("first").count(), 1, "never sent twice");
}

#[test]
fn a_session_started_again_before_notchling_looks_holds_no_message_of_the_old_process() {
    for a_turn_ran in [false, true] {
        let (mut e, first) = queued();
        starts_again(&e, Some(10 * MINUTE));
        if a_turn_ran {
            let turn = [
                operation(11 * MINUTE, "dequeue"),
                user(11 * MINUTE, "typed in the terminal"),
            ];
            e.now(START, &turn);
        }
        e.restart_notchling();
        e.r.at(T0 + START);
        e.r.send("job-idle", "second");
        let mut p = e.postmen.postman(IDLE);
        let left = leaves(&e, &mut p, &first, START);
        assert_eq!(left, START + VERIFY_LOOK_MS);
        assert_eq!(e.state(&first), LOST, "a turn ran: {a_turn_ran}");
        until(&e, &mut p, (left, left + 3 * MINUTE), |e| {
            e.r.typed().contains("second")
        });
        assert_eq!(e.r.typed().matches("first").count(), 1);
    }
}

#[test]
fn a_restart_of_notchling_alone_leaves_the_message_in_the_queue_until_it_is_read() {
    let (mut e, first) = queued();
    e.r.files.set_status(IDLE, "busy");
    e.restart_notchling();
    let second = e.r.send("job-idle", "second");
    let mut p = e.postmen.postman(IDLE);
    for at in (START..START + 5 * MINUTE).step_by(1_000) {
        p.pass(e.r.at(T0 + at));
        assert_eq!(e.state(&first), IN_QUEUE);
    }
    assert_eq!(e.state(&second.id), Some((State::Queued, None)));
    let read = START + 5 * MINUTE;
    e.now(read, &[operation(read, "dequeue"), user(read, "first")]);
    p.pass(e.r.at(T0 + read));
    assert_eq!(e.r.row(&first), None, "read, so sent");
    assert_eq!(e.r.typed().matches("first").count(), 1, "never sent twice");
}

#[test]
fn a_message_the_old_process_took_out_of_its_queue_is_unsure_not_lost() {
    let (mut e, first) = queued();
    e.now(20_000, &[operation(20_000, "dequeue")]);
    dies(&e);
    e.restart_notchling();
    let mut p = e.postmen.postman(IDLE);
    leaves(&e, &mut p, &first, START);
    assert_eq!(e.state(&first), DROPPED);
}

#[test]
fn a_process_with_no_known_start_ends_as_unsure() {
    let e = env();
    set_process(&e, Some((100, None)));
    let first = e.in_queue("first").id;
    starts_again(&e, None);
    let mut p = e.postmen.postman(IDLE);
    leaves(&e, &mut p, &first, START);
    assert_eq!(e.state(&first), DROPPED);
}

#[test]
fn session_files_that_cannot_be_read_end_the_wait_as_unsure() {
    let (mut e, first) = queued();
    e.r.files.unread.store(true, Ordering::SeqCst);
    e.restart_notchling();
    let mut p = e.postmen.postman(IDLE);
    let left = leaves(&e, &mut p, &first, START);
    assert_eq!(left, START + GONE_AFTER_MS + VERIFY_LOOK_MS);
    assert_eq!(e.state(&first), DROPPED);
}

#[test]
fn a_session_read_as_gone_for_a_moment_keeps_its_queue() {
    let (e, first) = queued();
    let row = e.r.row(&first).unwrap();
    e.r.files.set_status(IDLE, "busy");
    let look = |ms: i64| e.verifier.watch(&row, super::tests::before(&row), T0 + ms);
    set_process(&e, None);
    assert_eq!(look(START), QueuedVerdict::Stay);
    set_process(&e, Some(RUNS));
    assert_eq!(look(START + 20_000), QueuedVerdict::Stay);
    assert_eq!(look(START + 10 * MINUTE), QueuedVerdict::Stay);
    assert_eq!(e.verifier.next_look_ms(&row), None);
}

#[test]
fn an_idle_session_that_leaves_a_message_in_its_queue_ends_the_wait_as_unsure() {
    let (e, first) = queued();
    let mut p = e.postmen.postman(IDLE);
    let left = leaves(&e, &mut p, &first, START);
    assert_eq!(left, START + GONE_AFTER_MS + VERIFY_LOOK_MS);
    assert_eq!(e.state(&first), DROPPED);
}

#[test]
fn a_lost_message_holds_the_next_one_as_long_as_an_unsure_one() {
    let (mut e, first) = queued();
    starts_again(&e, Some(10 * MINUTE));
    e.restart_notchling();
    e.r.at(T0 + START);
    e.r.send("job-idle", "second");
    let mut p = e.postmen.postman(IDLE);
    let left = leaves(&e, &mut p, &first, START);
    assert_eq!(e.state(&first), LOST);
    let shown = e.r.row(&first).unwrap().aside_at_ms;
    assert_eq!(shown, Some(T0 + left + UNSURE_HOLD_MS), "Chat counts down");
    let went = until(&e, &mut p, (left, left + 3 * MINUTE), |e| {
        e.r.typed().contains("second")
    });
    assert_eq!(went, left + UNSURE_HOLD_MS);
}

#[test]
fn retry_or_remove_of_a_lost_message_lets_the_next_one_go_at_once() {
    for op in ["outbox.resend", "outbox.remove"] {
        let (mut e, first) = queued();
        starts_again(&e, Some(10 * MINUTE));
        e.restart_notchling();
        e.r.at(T0 + START);
        let second = e.r.send("job-idle", "second").id;
        let mut p = e.postmen.postman(IDLE);
        let left = leaves(&e, &mut p, &first, START);
        assert_eq!(e.state(&first), LOST);
        let args = json!({"id": first});
        e.r.ops.call(&app(), op, &args).unwrap();
        let words = match op {
            "outbox.resend" => "first\n\nsecond",
            _ => "second",
        };
        e.later(left + 2_000, vec![user(left + 2_000, words)]);
        until(&e, &mut p, (left, left + 10_000), |e| {
            e.r.row(&second).is_none()
        });
        assert_eq!(e.r.row(&first), None, "{op}");
        let (typed, asked) = (e.r.typed(), usize::from(op == "outbox.resend"));
        assert_eq!(typed.matches("first").count(), 1 + asked, "{op}");
        assert_eq!(typed.matches("second").count(), 1, "{op}");
        assert!(typed.rfind("first") < typed.find("second"), "{op}");
    }
}

#[test]
fn a_clock_step_leaves_a_message_in_the_queue_of_a_process_that_lives_on() {
    for step in [-600 * MINUTE, 600 * MINUTE] {
        for restarts in [false, true] {
            let mut e = env();
            e.r.files.ticks.lock().unwrap().insert(RUNS.0, 4_200);
            e.r.files.set_status(IDLE, "busy");
            let first = e.in_queue("first").id;
            let started = RUNS.1.map(|ms| ms + step);
            set_process(&e, Some((RUNS.0, started)));
            if restarts {
                e.restart_notchling();
            }
            let mut p = e.postmen.postman(IDLE);
            for at in (START + step..START + step + 5 * MINUTE).step_by(1_000) {
                p.pass(e.r.at(T0 + at));
                assert_eq!(e.state(&first), IN_QUEUE, "{step} {restarts}");
            }
        }
    }
}

#[test]
fn a_message_with_no_known_holder_is_never_called_lost_while_a_process_runs() {
    let (e, first) = queued();
    let row = Row {
        held_by: None,
        earlier: None,
        ..e.r.row(&first).unwrap()
    };
    starts_again(&e, Some(10 * MINUTE));
    let mut e = e;
    e.restart_notchling();
    let look = |ms: i64| e.verifier.watch(&row, super::tests::before(&row), T0 + ms);
    let said = (START..START + 2 * MINUTE)
        .step_by(1_000)
        .map(look)
        .find(|said| *said != QueuedVerdict::Stay);
    assert_eq!(said, Some(QueuedVerdict::Unsure));
}

#[test]
fn a_message_that_left_the_window_waits_until_its_session_is_idle() {
    let (mut e, first) = queued();
    e.r.files.set_status(IDLE, "busy");
    let page = "x".repeat(64 * 1024);
    let work: Vec<String> = (0..20).map(|n| user(MINUTE + n, &page)).collect();
    e.now(START, &work);
    e.restart_notchling();
    let mut p = e.postmen.postman(IDLE);
    for at in (START..START + 5 * MINUTE).step_by(1_000) {
        p.pass(e.r.at(T0 + at));
        assert_eq!(e.state(&first), IN_QUEUE);
    }
    e.r.files.set_status(IDLE, "idle");
    leaves(&e, &mut p, &first, START + 5 * MINUTE);
    assert_eq!(e.state(&first), DROPPED);
}

#[test]
fn one_idle_look_before_the_mac_slept_says_nothing_after_it() {
    let (e, first) = queued();
    let row = e.r.row(&first).unwrap();
    let look = |ms: i64| e.verifier.watch(&row, super::tests::before(&row), T0 + ms);
    assert_eq!(look(START), QueuedVerdict::Stay);
    let woke = START + 480 * MINUTE;
    assert_eq!(look(woke), QueuedVerdict::Stay, "the first look after it");
    assert_eq!(look(woke + 1_000), QueuedVerdict::Stay);
    e.r.files.set_status(IDLE, "busy");
    assert_eq!(look(woke + 2_000), QueuedVerdict::Stay);
    assert_eq!(e.verifier.next_look_ms(&row), None);
}
