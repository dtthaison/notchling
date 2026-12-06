use super::*;
use crate::outbox_runners::HostedSlot;
use notchling_engine::outbox::IN_QUEUE;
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
    assert_eq!(e.message, DELIVERED);
    assert_eq!(*seen.lock().unwrap(), vec![Some(State::InQueue)]);
}

#[test]
fn a_second_take_back_during_a_take_back_is_refused_as_busy() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("x", None);
    p.pass(b.at(T0));
    let nested: Arc<Mutex<Vec<String>>> = Arc::default();
    let (twin, id, log) = (b.clone(), row.id.clone(), nested.clone());
    *b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
        let said = twin.call(ops::OUTBOX_REMOVE, json!({"id": id}));
        log.lock()
            .unwrap()
            .push(said.err().map_or_else(String::new, |e| e.message));
    }));
    b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})).unwrap();
    assert_eq!(*nested.lock().unwrap(), vec![IN_QUEUE.to_string()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_take_back_with_no_host_is_an_error_not_a_delivery() {
    let slot = HostedSlot::default();
    let e = slot.take_back(BARE, "o1").unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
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

#[test]
fn a_queued_line_that_never_shows_in_the_transcript_becomes_unsure() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("lost", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    b.host.set(&row.id, Landed::No);
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    p.pass(b.at(T0 + 2 * TICK_MS + VERIFY_LOOK_MS));
    assert_eq!(b.state(&row.id), Some(State::Unsure));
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
    p.pass(b.at(T0 + 3 * TICK_MS + VERIFY_LOOK_MS - 1));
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
