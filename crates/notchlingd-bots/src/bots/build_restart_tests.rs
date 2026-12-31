use super::*;
use notchling_work::bots::Actor;
use std::panic::{catch_unwind, AssertUnwindSafe};

const PARTS: usize = 4;

fn two_rounds() -> Flow {
    let f = build_with(&[path::RED, GREEN]);
    f.delegate.reply(Ok(MERGE.into()));
    f
}

fn cut(f: &Flow, why: &str) {
    let ended = catch_unwind(AssertUnwindSafe(|| f.run()));
    assert!(ended.is_err(), "{why}");
    let now = f.clock.now_ms();
    f.store.end_run("run-1", now, Outcome::Interrupted).unwrap();
    f.boot();
}

fn ends_at_every_call(part: usize) {
    let whole = two_rounds();
    assert_eq!(whole.run(), RecipeOutcome::Pass);
    let calls = whole.wire.sent.lock().unwrap().clone();
    let mut every = Vec::new();
    for (at, method) in calls.iter().enumerate() {
        every.push(Ends::Before(at + 1));
        if *method != "GET" {
            every.push(Ends::After(at + 1));
        }
    }
    assert!(every.len() > 12, "{calls:?}");
    for ends in every.into_iter().skip(part).step_by(PARTS) {
        let f = two_rounds();
        let why = format!("{ends:?}");
        *f.wire.ends.lock().unwrap() = Some(ends);
        cut(&f, &why);
        assert_eq!(f.run(), RecipeOutcome::Pass, "{why}");
        f.ready_once(&why);
        let paid = (f.wrote(), f.delegate.asked().len());
        assert_eq!(paid, (2, 2), "{why}");
        assert_eq!(f.done("push").len(), 2, "{why}");
    }
}

#[test]
fn a_daemon_that_ends_at_a_call_to_github_pays_nothing_twice_part_1() {
    ends_at_every_call(0);
}

#[test]
fn a_daemon_that_ends_at_a_call_to_github_pays_nothing_twice_part_2() {
    ends_at_every_call(1);
}

#[test]
fn a_daemon_that_ends_at_a_call_to_github_pays_nothing_twice_part_3() {
    ends_at_every_call(2);
}

#[test]
fn a_daemon_that_ends_at_a_call_to_github_pays_nothing_twice_part_4() {
    ends_at_every_call(3);
}

#[test]
fn a_daemon_that_ends_while_the_checks_run_writes_and_reviews_nothing_again() {
    for n in 1..=4 {
        let f = two_rounds();
        *f.machine.ends.lock().unwrap() = Some(n);
        let why = format!("check {n}");
        cut(&f, &why);
        assert_eq!(f.run(), RecipeOutcome::Pass, "{why}");
        f.ready_once(&why);
        assert_eq!((f.wrote(), f.delegate.asked().len()), (2, 2), "{why}");
        assert_eq!(f.machine.seen.lock().unwrap().len(), 5, "{why}");
    }
}

#[test]
fn a_daemon_that_ends_while_the_model_writes_does_not_count_that_run() {
    let f = build();
    *f.model.before.lock().unwrap() = Some(Box::new(|n| assert!(n != 1, "the daemon ended")));
    cut(&f, "writing");
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("written again");
    assert_eq!(f.wrote(), 2);
    assert_eq!(f.store.build_state(ITEM).unwrap().writer_runs, 1);
}

#[test]
fn a_stuck_build_queued_again_goes_on_to_a_ready_pull_request() {
    let f = build();
    for _ in 0..3 {
        f.write.fail_next("POST", "/pulls", 422);
    }
    for n in 0..3 {
        assert_eq!(f.run(), RecipeOutcome::Failed, "{n}");
        f.clock.advance(1);
    }
    assert_eq!(f.run(), RecipeOutcome::Blocked);
    assert_eq!(f.item().state, State::Stuck);
    f.clock.advance(1);

    let pinned = f.item().pinned_sha.unwrap();
    let now = f.clock.now_ms();
    assert!(f
        .store
        .queue_again(ITEM, &pinned, now, None, &Actor::code())
        .unwrap());
    assert_eq!(f.item().detail.as_deref(), Some("publishing"));
    assert_eq!(f.run(), RecipeOutcome::Pass);
    f.ready_once("queued again");
    assert_eq!((f.wrote(), f.delegate.asked().len()), (1, 1));
}
