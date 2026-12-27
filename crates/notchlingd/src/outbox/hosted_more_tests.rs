use super::*;
use crate::outbox_runners::HostedSlot;
use notchling_engine::outbox::{Why, VERIFY_LOOK_MS};

fn texts(b: &Bench) -> Vec<String> {
    b.host
        .prompts
        .lock()
        .unwrap()
        .iter()
        .map(|call| call.1.clone())
        .collect()
}

#[test]
fn steer_goes_past_a_message_waiting_in_the_queue() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let later = b.send("later", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&later.id), Some(State::InQueue));
    let now = b.send("now", steer());
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.host.calls(), 2);
    assert_eq!(b.host.prompts.lock().unwrap()[1].3, Handoff::Steer);
    assert_eq!(b.row(&now.id), None);
    assert_eq!(b.state(&later.id), Some(State::InQueue));
}

#[test]
fn a_queued_message_still_waits_behind_the_queue() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let first = b.send("first", None);
    p.pass(b.at(T0));
    let second = b.send("second", None);
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.host.calls(), 1);
    assert_eq!(b.state(&first.id), Some(State::InQueue));
    assert_eq!(b.state(&second.id), Some(State::Queued));
}

#[test]
fn a_pass_during_a_take_back_leaves_the_row_alone() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("x", None);
    p.pass(b.at(T0));
    let seen: Arc<Mutex<Vec<Option<State>>>> = Arc::default();
    let (twin, id, log) = (b.clone(), row.id.clone(), seen.clone());
    *b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
        twin.host.set(&id, Landed::Taken);
        let mut other = postmen(&twin).postman(SESSION);
        other.pass(twin.at(T0 + TICK_MS));
        log.lock().unwrap().push(twin.state(&id));
    }));
    let e = b
        .call(ops::OUTBOX_REMOVE, json!({"id": row.id}))
        .unwrap_err();
    assert_eq!(e.message, STARTED);
    assert_eq!(*seen.lock().unwrap(), vec![Some(State::InQueue)]);
}

#[test]
fn a_second_take_back_waits_for_the_first_and_finds_the_row_gone() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("x", None);
    p.pass(b.at(T0));
    let long = std::time::Duration::from_secs(20);
    let (inside_tx, inside_rx) = std::sync::mpsc::channel();
    let ops = b.outbox.clone();
    *b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
        inside_tx.send(()).unwrap();
        assert!(ops.until_a_take_back_waits(long));
    }));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})));
        inside_rx.recv_timeout(long).unwrap();
        let second = b.outbox.take_back_latest(SESSION).unwrap_err();
        assert_eq!(second.message, "nothing is queued");
        first.join().unwrap().unwrap();
    });
    assert_eq!(*b.host.taken_back.lock().unwrap(), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn an_empty_host_slot_holds_no_message() {
    use crate::outbox_runners::Back;
    let slot = HostedSlot::default();
    assert_eq!(slot.take_back(BARE, "o1").unwrap(), Back::Absent);
}

#[test]
fn marking_a_queued_line_as_sent_is_refused_and_takes_nothing_back() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    let e = b
        .call(ops::OUTBOX_REMOVE, json!({"id": row.id, "sent": true}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(b.host.taken_back.lock().unwrap().is_empty());
    assert_eq!(b.state(&row.id), Some(State::InQueue));
}

#[test]
fn unsay_leaves_a_message_that_may_already_be_in_the_session() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    let current = b.row(&row.id).unwrap();
    let moved = b.outbox.store().set_state_of(
        &current,
        &[State::InQueue],
        State::Unsure,
        Some(Why::Dropped),
        None,
        T0,
    );
    assert_eq!(moved, Ok(true));
    let _who = bind_identity(Some(verified(ME)));
    let e = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(b.state(&row.id), Some(State::Unsure));
}

fn looks(b: &Bench, p: &mut Postman, (from, to): (i64, i64)) {
    let steps = usize::try_from(TICK_MS).unwrap();
    for at in (from..=to).step_by(steps) {
        p.pass(b.at(at));
    }
}

#[test]
fn a_queued_line_that_never_shows_in_the_transcript_becomes_unsure() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("lost", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    b.host.set(&row.id, Landed::No);
    let from = T0 + TICK_MS;
    looks(&b, &mut p, (from, from + VERIFY_LOOK_MS - TICK_MS));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    p.pass(b.at(from + VERIFY_LOOK_MS));
    assert_eq!(b.state(&row.id), Some(State::Unsure));
    let why = b.row(&row.id).unwrap().why;
    assert_eq!(
        why,
        Some(Why::NotFound),
        "no line came: nothing was dropped"
    );
}

#[test]
fn a_line_that_shows_up_late_resets_the_wait() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("slow", None);
    p.pass(b.at(T0));
    b.host.set(&row.id, Landed::No);
    p.pass(b.at(T0 + TICK_MS));
    b.host.set(&row.id, Landed::Queued);
    p.pass(b.at(T0 + 2 * TICK_MS));
    b.host.set(&row.id, Landed::No);
    let from = T0 + 3 * TICK_MS;
    looks(&b, &mut p, (from, from + VERIFY_LOOK_MS - TICK_MS));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
}

#[test]
fn a_line_missing_before_the_mac_slept_gets_a_fresh_wait_after_it() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("slept", None);
    p.pass(b.at(T0));
    b.host.set(&row.id, Landed::No);
    p.pass(b.at(T0 + TICK_MS));
    p.pass(b.at(T0 + 480 * 60_000));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
}

#[test]
fn messages_said_by_a_session_are_never_joined_into_one() {
    let (b, mut p) = bench();
    let by = Some(json!({"by": ME}));
    b.send("one", by.clone());
    b.send("two", by);
    p.pass(b.at(T0));
    assert_eq!(texts(&b), vec!["one".to_string(), "two".to_string()]);
}

#[test]
fn plain_messages_still_join() {
    let (b, mut p) = bench();
    b.send("one", None);
    b.send("two", None);
    p.pass(b.at(T0));
    assert_eq!(texts(&b), vec!["one\n\ntwo".to_string()]);
}

#[test]
fn a_joined_message_in_the_host_queue_is_removed_whole_or_not_at_all() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let one = b.send("one", None);
    b.send("two", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&one.id), Some(State::InQueue));
    let remove = |from: &str| {
        let args = json!({"id": one.id, "from": from});
        b.outbox.call(&app(), ops::OUTBOX_REMOVE, &args)
    };
    let refused = remove("one").unwrap_err();
    assert_eq!(refused.message, notchling_engine::outbox::CHANGED);
    assert_eq!(b.state(&one.id), Some(State::InQueue), "two is still in it");
    assert!(b.host.taken_back.lock().unwrap().is_empty());
    assert_eq!(remove("one\n\ntwo").unwrap(), json!({"removed": true}));
    assert_eq!(b.row(&one.id), None);
    assert_eq!(*b.host.taken_back.lock().unwrap(), vec![one.id.clone()]);
}

#[test]
fn a_steer_that_waits_in_the_host_is_watched_behind_the_queue() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.steer_queues.store(true, Ordering::SeqCst);
    let later = b.send("later", None);
    p.pass(b.at(T0));
    let now = b.send("now", steer());
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.state(&now.id), Some(State::InQueue));
    b.host.set(&now.id, Landed::Taken);
    p.pass(b.at(T0 + 2 * TICK_MS));
    assert_eq!(b.row(&now.id), None, "the steer landed in the turn");
    assert_eq!(b.state(&later.id), Some(State::InQueue));
    b.host.set(&later.id, Landed::Taken);
    p.pass(b.at(T0 + 3 * TICK_MS));
    assert_eq!(b.row(&later.id), None);
}

#[test]
fn a_steer_the_host_dropped_behind_the_queue_goes_unsure() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.steer_queues.store(true, Ordering::SeqCst);
    let later = b.send("later", None);
    p.pass(b.at(T0));
    let now = b.send("now", steer());
    p.pass(b.at(T0 + TICK_MS));
    b.host.set(&now.id, Landed::Dropped);
    p.pass(b.at(T0 + 2 * TICK_MS));
    assert_eq!(b.state(&now.id), Some(State::Unsure));
    assert_eq!(b.row(&now.id).unwrap().why, Some(Why::Dropped));
    assert_eq!(b.state(&later.id), Some(State::InQueue));
}

fn steer_by_me() -> Option<Value> {
    Some(json!({"delivery": "steer", "by": ME}))
}

#[test]
fn every_steer_behind_the_queue_goes_in_one_pass() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let later = b.send("later", None);
    p.pass(b.at(T0));
    let one = b.send("one", steer_by_me());
    let two = b.send("two", steer_by_me());
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(texts(&b), ["later", "one", "two"]);
    assert_eq!(b.row(&one.id), None);
    assert_eq!(b.row(&two.id), None);
    assert_eq!(b.state(&later.id), Some(State::InQueue));
}

#[test]
fn steers_that_wait_in_the_host_all_go_in_one_pass() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.steer_queues.store(true, Ordering::SeqCst);
    b.send("later", None);
    p.pass(b.at(T0));
    let one = b.send("one", steer_by_me());
    let two = b.send("two", steer_by_me());
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(texts(&b), ["later", "one", "two"]);
    assert_eq!(b.state(&one.id), Some(State::InQueue));
    assert_eq!(b.state(&two.id), Some(State::InQueue));
}

#[test]
fn a_line_that_never_came_gets_a_fresh_wait_when_the_message_goes_again() {
    use crate::outbox_postman::Verifier;
    use notchling_engine::outbox::QueuedVerdict;
    use notchling_engine::transcript::sent::Seen;
    let (b, _p) = bench();
    let row = b.send("x", None);
    let host: Arc<dyn Hosted> = b.host.clone();
    let nap: Nap = Arc::new(|_| {});
    let verifier = HostedVerifier::with_parts(host, Arc::new(|| T0), nap);
    for at in (0..VERIFY_LOOK_MS).step_by(10_000) {
        let early = verifier.watch(&row, Seen::default(), T0 + at);
        assert!(matches!(early, QueuedVerdict::Stay));
    }
    let late = verifier.watch(&row, Seen::default(), T0 + VERIFY_LOOK_MS);
    assert!(matches!(late, QueuedVerdict::Unsure));
    let again = verifier.watch(&row, Seen::default(), T0 + VERIFY_LOOK_MS + 1);
    assert!(
        matches!(again, QueuedVerdict::Stay),
        "a new wait, not the old one"
    );
}

#[test]
fn a_retry_of_a_message_the_host_already_queued_takes_no_row_with_it() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.late.store(true, Ordering::SeqCst);
    let first = b.send("first", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&first.id), Some(State::Waiting));
    b.host.late.store(false, Ordering::SeqCst);
    let second = b.send("second", None);
    let retry = b.row(&first.id).unwrap().next_ms.unwrap();
    p.pass(b.at(retry));
    assert_eq!(texts(&b), ["first"], "the host already has it");
    assert_eq!(b.state(&first.id), Some(State::InQueue));
    let kept = b.row(&second.id).map(|row| row.text);
    assert_eq!(kept.as_deref(), Some("second"));
    b.host.set(&first.id, Landed::Taken);
    p.pass(b.at(retry + TICK_MS));
    p.pass(b.at(retry + 2 * TICK_MS));
    assert_eq!(b.row(&first.id), None);
    assert_eq!(texts(&b), ["first", "second"]);
}

#[test]
fn a_retry_the_host_never_queued_goes_alone_under_its_own_id() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.late.store(true, Ordering::SeqCst);
    let first = b.send("first", None);
    p.pass(b.at(T0));
    b.host.set(&first.id, Landed::No);
    b.host.late.store(false, Ordering::SeqCst);
    let second = b.send("second", None);
    let retry = b.row(&first.id).unwrap().next_ms.unwrap();
    p.pass(b.at(retry));
    assert_eq!(texts(&b), ["first", "first"], "its text never changes");
    assert!(b.row(&second.id).is_some());
}

#[test]
fn a_steer_behind_a_message_that_went_unsure_is_still_watched() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.steer_queues.store(true, Ordering::SeqCst);
    let later = b.send("later", None);
    p.pass(b.at(T0));
    let now = b.send("now", steer());
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.state(&now.id), Some(State::InQueue));
    b.host.set(&later.id, Landed::Dropped);
    let next = p.pass(b.at(T0 + 2 * TICK_MS));
    assert_eq!(b.state(&later.id), Some(State::Unsure));
    assert!(
        matches!(next, Next::At(at) if at <= T0 + 3 * TICK_MS),
        "the steer behind it is looked at on the next tick"
    );
    b.host.set(&now.id, Landed::Taken);
    p.pass(b.at(T0 + 3 * TICK_MS));
    assert_eq!(b.row(&now.id), None, "the steer landed in the turn");
    assert_eq!(b.state(&later.id), Some(State::Unsure));
}

#[test]
fn unsay_leaves_a_message_that_turned_unsure_after_it_was_read() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    let seen = b.row(&row.id).unwrap();
    let store = b.outbox.store();
    let moved = store.set_state_of(
        &seen,
        &[State::InQueue],
        State::Unsure,
        Some(Why::Dropped),
        None,
        T0,
    );
    assert_eq!(moved, Ok(true));
    let e = b.outbox.unsay_row(&seen).unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(b.state(&row.id), Some(State::Unsure));
}

#[test]
fn unsay_reaches_a_message_said_to_a_codex_session_without_the_agent_host() {
    use notchling_engine::outbox::{New, Tool};
    let (b, _p) = bench();
    let new = New {
        session: "codex:t1".to_string(),
        tool: Tool::Codex,
        text: "x".to_string(),
        options: Some(json!({"by": ME})),
        via: Via::Chat,
        clear_box: false,
    };
    let row = b.outbox.store().insert(&new, T0).unwrap();
    let _who = bind_identity(Some(verified(ME)));
    let done = b
        .agent_call(
            ops::SESSION_UNSAY,
            json!({"id": "codex:t1", "outbox": row.id}),
        )
        .unwrap();
    assert_eq!(done, json!({"unsaid": true}));
    assert!(b.row(&row.id).is_none());
    assert!(b.host.asked_back.lock().unwrap().is_empty());
}

fn two_waiting(b: &Bench, p: &mut Postman) -> (Row, Row) {
    b.host.working.store(true, Ordering::SeqCst);
    let first = b.send("first", None);
    p.pass(b.at(T0));
    let second = b.send("second", None);
    p.pass(b.at(T0 + TICK_MS));
    (first, second)
}

#[test]
fn a_take_back_takes_the_newest_message_that_can_go() {
    let (b, mut p) = bench();
    let (first, second) = two_waiting(&b, &mut p);
    assert_eq!(b.state(&second.id), Some(State::Queued));
    assert_eq!(
        b.outbox.take_back_latest(SESSION).unwrap(),
        json!({"taken": true})
    );
    assert_eq!(b.row(&second.id), None);
    assert_eq!(b.state(&first.id), Some(State::InQueue));
    assert!(b.host.taken_back.lock().unwrap().is_empty());
    b.outbox.take_back_latest(SESSION).unwrap();
    assert_eq!(b.row(&first.id), None);
    assert_eq!(*b.host.taken_back.lock().unwrap(), vec![first.id.clone()]);
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, "nothing is queued");
}

#[test]
fn a_waiting_row_the_host_already_queued_goes_through_the_host() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.late.store(true, Ordering::SeqCst);
    let row = b.send("landed", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::Waiting));
    assert_eq!(b.host.is(&row.id), Landed::Queued);
    assert_eq!(
        b.outbox.take_back_latest(SESSION).unwrap(),
        json!({"taken": true})
    );
    assert_eq!(*b.host.taken_back.lock().unwrap(), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_waiting_row_the_host_already_took_is_refused_not_deleted() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.late.store(true, Ordering::SeqCst);
    let row = b.send("landed", None);
    p.pass(b.at(T0));
    b.host.set(&row.id, Landed::Taken);
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, STARTED);
    assert!(b.row(&row.id).is_some());
}

#[test]
fn a_waiting_row_the_host_never_saw_is_removed_locally() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    b.host.fail.store(true, Ordering::SeqCst);
    let row = b.send("never", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::Waiting));
    assert_eq!(
        b.outbox.take_back_latest(SESSION).unwrap(),
        json!({"taken": true})
    );
    assert!(b.host.taken_back.lock().unwrap().is_empty());
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_queued_message_whose_host_died_is_lost_and_retry_sends_it_once() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("x", None);
    p.pass(b.at(T0));
    b.host.closed.store(true, Ordering::SeqCst);
    b.host.apart.store(true, Ordering::SeqCst);
    let mut wait = |from: i64| {
        for at in (from..=from + 2 * VERIFY_LOOK_MS).step_by(TICK_MS as usize) {
            p.pass(b.at(at));
        }
        b.row(&row.id).map(|row| (row.state, row.why))
    };
    let held = wait(T0 + TICK_MS);
    assert_eq!(held, Some((State::InQueue, None)), "a terminal hosts it");
    b.host.apart.store(false, Ordering::SeqCst);
    b.host.working.store(false, Ordering::SeqCst);
    let ended = wait(T0 + 3 * VERIFY_LOOK_MS);
    assert_eq!(ended, Some((State::Unsure, Some(Why::Lost))));
    assert_eq!(b.host.calls(), 1, "never sent again by itself");
    b.call(ops::OUTBOX_RESEND, json!({"id": row.id})).unwrap();
    assert_eq!(wait(T0 + 6 * VERIFY_LOOK_MS), None, "Retry sends it");
    assert_eq!(b.host.calls(), 2);
}
