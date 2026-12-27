use super::ended_tests::{
    during_the_respawn, listed, note, noted, refusing, resend, respawns, runs, typed_times,
    CANT_WAKE, CANT_WAKE_SHOWN, NEVER_UP_MS, NO_JOB,
};
use crate::acting_ops_tests::PROMPT;
use crate::outbox_courier::Courier;
use crate::outbox_postman::Postman;
use crate::outbox_respawn::Respawns;
use crate::outbox_testkit::{rig, FakeFiles, Rig, IDLE, T0};
use notchling_engine::outbox::{Job, Row, State, DONE_STOPS_AFTER_TRIES, WAKE_AFTER_MS};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[path = "stopped_tests.rs"]
mod stopped_tests;
#[path = "untyped_tests.rs"]
mod untyped_tests;

const SECOND: i64 = 1_000;
const LEFT_BEHIND: [&str; 5] = ["working", "blocked", "failed", "idle", ""];

fn waits(r: &Rig, p: &mut Postman, (from, to): (i64, i64)) {
    for at in (from..to).step_by(1_000) {
        p.pass(r.at(T0 + at));
        assert_eq!((respawns(r), r.typed().as_str()), (0, ""), "{at}");
    }
}

fn dead(r: &Rig) -> (Row, Postman) {
    dies(r, "working");
    let row = r.send("job-idle", "are you there?");
    (row, r.postmen.postman(IDLE))
}

fn said(r: &Rig, row: &Row) -> Value {
    listed(r, &row.id)["why"].clone()
}

fn dies(r: &Rig, state: &str) {
    r.files.set_state(IDLE, state);
    r.files.processes.lock().unwrap().remove(IDLE);
    r.files.statuses.lock().unwrap().remove(IDLE);
}

#[test]
fn a_message_to_a_session_whose_process_is_gone_wakes_it_whatever_its_file_says() {
    for state in LEFT_BEHIND {
        let r = rig();
        dies(&r, state);
        let postmen = r.restarted();
        let row = r.send("job-idle", "are you there?");
        let mut p = postmen.postman(IDLE);
        waits(&r, &mut p, (0, WAKE_AFTER_MS));
        assert_eq!(r.attaches(), 0, "{state}");
        p.pass(r.at(T0 + WAKE_AFTER_MS));
        assert_eq!((respawns(&r), r.attaches()), (1, 1), "{state}");
        assert_eq!(typed_times(&r, "are you there?"), 1, "{state}");
        assert_eq!(r.row(&row.id), None, "{state}: it went in");
        assert_eq!(noted(&r), [note("sent", None, None)], "{state}");
    }
}

#[test]
fn the_row_says_that_the_session_is_being_woken_until_the_message_is_in() {
    let r = rig();
    let (row, mut p) = dead(&r);
    p.pass(r.at(T0));
    assert_eq!(listed(&r, &row.id)["state"], "waiting");
    assert_eq!(said(&r, &row), "waking");
    waits(&r, &mut p, (SECOND, WAKE_AFTER_MS));
    assert_eq!(said(&r, &row), "waking");
    p.pass(r.at(T0 + WAKE_AFTER_MS));
    let sent = r.room.named("outbox.changed");
    let sending = sent.iter().rfind(|c| c["row"]["state"] == "sending");
    assert_eq!(sending.unwrap()["row"]["why"], "waking");
    assert_eq!(r.row(&row.id), None);
}

#[test]
fn a_session_claude_code_starts_again_itself_is_not_woken_a_second_time() {
    for came_back in [SECOND, 20 * SECOND, WAKE_AFTER_MS - SECOND] {
        let r = rig();
        let (row, mut p) = dead(&r);
        waits(&r, &mut p, (0, came_back));
        runs(&r.files);
        r.files.set_status(IDLE, "idle");
        p.pass(r.at(T0 + came_back));
        assert_eq!(respawns(&r), 0, "{came_back}");
        assert_eq!(typed_times(&r, "are you there?"), 1);
        assert_eq!(r.row(&row.id), None);
    }
}

fn comes_back_at_look(files: &Arc<FakeFiles>, looks: usize) {
    let then = files.clone();
    *files.during.lock().unwrap() = Some(Box::new(move || match looks {
        1 => runs(&then),
        _ => comes_back_at_look(&then, looks - 1),
    }));
}

#[test]
fn a_process_that_shows_up_right_before_the_wake_stops_it() {
    for looks in 1..=3 {
        let r = rig();
        let (row, mut p) = dead(&r);
        waits(&r, &mut p, (0, WAKE_AFTER_MS));
        comes_back_at_look(&r.files, looks);
        p.pass(r.at(T0 + WAKE_AFTER_MS));
        assert_eq!(respawns(&r), 0, "look {looks}");
        assert!(r.files.during.lock().unwrap().is_none(), "look {looks}");
        assert_eq!(typed_times(&r, "are you there?"), 1);
        assert_eq!(r.row(&row.id), None);
    }
}

#[test]
fn a_wake_that_fails_says_why_tries_again_and_then_offers_a_button_that_wakes() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let (row, mut p) = dead(&r);
    waits(&r, &mut p, (0, WAKE_AFTER_MS));
    let mut at = WAKE_AFTER_MS;
    for tries in 1..=DONE_STOPS_AFTER_TRIES {
        p.pass(r.at(T0 + at));
        assert_eq!(u32::try_from(respawns(&r)).unwrap(), tries);
        let wire = listed(&r, &row.id);
        assert_eq!(
            (&wire["state"], &wire["why"]),
            (&"waiting".into(), &"wake".into())
        );
        assert_eq!(wire["error"], CANT_WAKE_SHOWN);
        at = r.row(&row.id).unwrap().next_ms.unwrap() - T0;
    }
    p.pass(r.at(T0 + at));
    assert_eq!(
        r.row(&row.id).unwrap().state,
        State::Stopped,
        "Resume and Send"
    );
    assert_eq!(r.typed(), "");
    r.launched.refuses.store(false, Ordering::SeqCst);
    r.show(PROMPT);
    during_the_respawn(&r, |files| {
        runs(files);
        files.set_status(IDLE, "idle");
    });
    let before = respawns(&r);
    resend(&r, &row.id).unwrap();
    p.pass(r.at(T0 + at + SECOND));
    assert_eq!(respawns(&r), before + 1);
    assert_eq!(typed_times(&r, "are you there?"), 1);
    assert_eq!(r.row(&row.id), None);
}

#[test]
fn a_session_that_starts_slowly_is_not_started_twice_at_once() {
    let r = rig();
    r.starting.store(NEVER_UP_MS, Ordering::SeqCst);
    let (row, mut p) = dead(&r);
    waits(&r, &mut p, (0, WAKE_AFTER_MS));
    p.pass(r.at(T0 + WAKE_AFTER_MS));
    assert_eq!((respawns(&r), r.typed().as_str()), (1, ""));
    let next = r.row(&row.id).unwrap().next_ms.unwrap() - T0;
    for at in (WAKE_AFTER_MS + SECOND..next).step_by(1_000) {
        p.pass(r.at(T0 + at));
        assert_eq!(respawns(&r), 1, "{at}");
    }
}

#[test]
fn a_mac_that_slept_gives_claude_code_its_time_again() {
    let r = rig();
    let (_row, mut p) = dead(&r);
    waits(&r, &mut p, (0, 5 * SECOND));
    let woke = 3_600 * SECOND;
    waits(&r, &mut p, (woke, woke + WAKE_AFTER_MS));
    p.pass(r.at(T0 + woke + WAKE_AFTER_MS));
    assert_eq!(respawns(&r), 1);
}

fn stopped_at_look(files: &Arc<FakeFiles>, looks: usize) {
    let then = files.clone();
    *files.during.lock().unwrap() = Some(Box::new(move || match looks {
        1 => then.set_state(IDLE, "stopped"),
        _ => stopped_at_look(&then, looks - 1),
    }));
}

#[test]
fn a_stop_right_before_the_wake_ends_it_with_nothing_started() {
    for looks in 1..=3 {
        let r = rig();
        let (row, mut p) = dead(&r);
        waits(&r, &mut p, (0, WAKE_AFTER_MS));
        stopped_at_look(&r.files, looks);
        for more in [0, 60 * SECOND, 120 * SECOND] {
            p.pass(r.at(T0 + WAKE_AFTER_MS + more));
        }
        assert!(r.files.during.lock().unwrap().is_none(), "look {looks}");
        assert_eq!((respawns(&r), r.attaches()), (0, 0), "look {looks}");
        assert_eq!(r.row(&row.id).unwrap().state, State::Stopped, "{looks}");
    }
}

#[test]
fn a_move_that_ends_while_the_session_is_looked_at_is_seen() {
    let r = rig();
    dies(&r, "stopped");
    let row = r.send("job-idle", "are you there?");
    let (acting, clock) = (r.acting.clone(), r.clock.clone());
    *r.files.during.lock().unwrap() = Some(Box::new(move || {
        clock.store(T0 + 5, Ordering::SeqCst);
        acting.respawns.moved(IDLE, T0 + 5, None, None);
    }));
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.row(&row.id).unwrap().state, State::Waiting);
    assert_eq!(said(&r, &row), "waking");
}

#[test]
fn a_start_is_judged_by_the_clock_and_not_by_when_the_pass_began() {
    type Marks = fn(&Respawns, i64);
    let marks: [(&str, Marks); 2] = [
        ("moved", |marks, at| marks.moved(IDLE, at, None, None)),
        ("ran", |marks, at| marks.ran(IDLE, at, None)),
    ];
    for (name, mark) in marks {
        for (marked, job) in [(90 * SECOND, Job::Vanished), (0, Job::Stopped)] {
            let r = rig();
            dies(&r, "stopped");
            let row = r.send("job-idle", "are you there?");
            mark(&r.acting.respawns, T0 + marked);
            r.at(T0 + 90 * SECOND);
            let facts = r.courier.facts(&row, T0);
            assert_eq!(facts.job, job, "{name} at {marked}");
        }
    }
}

#[test]
fn a_session_that_is_gone_after_a_slow_message_still_gets_its_minute() {
    let r = rig();
    r.send("job-idle", "first");
    let args = crate::outbox_ops::SendArgs {
        id: "job-idle".into(),
        text: "second".into(),
        clear_box: false,
        options: Some(serde_json::json!({"model": "opus"})),
        via: notchling_engine::outbox::Via::Chat,
    };
    let second = r.ops.send(&args).unwrap();
    let (files, clock) = (r.files.clone(), r.clock.clone());
    *r.verifier.during_wait.lock().unwrap() = Some(Box::new(move || {
        clock.store(T0 + 61_000, Ordering::SeqCst);
        files.vanish(IDLE);
    }));
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let state = |r: &Rig| r.row(&second.id).unwrap().state;
    assert_eq!((typed_times(&r, "first"), state(&r)), (1, State::Waiting));
    p.pass(r.at(T0 + 61_000 + 59_999));
    assert_eq!(state(&r), State::Waiting);
    p.pass(r.at(T0 + 61_000 + 60_000));
    assert_eq!(state(&r), State::Gone);
}
