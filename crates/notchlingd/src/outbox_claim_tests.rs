use super::*;
use crate::outbox_ops::Owner;
use notchling_engine::outbox::{BEING_SENT, BUSY, IN_QUEUE};
use std::sync::mpsc::channel;
use std::time::Duration;

const LONG: Duration = Duration::from_secs(20);

fn late_row(b: &Bench, p: &mut Postman, options: Option<Value>) -> Row {
    b.host.working.store(true, Ordering::SeqCst);
    b.host.late.store(true, Ordering::SeqCst);
    let row = b.send("late", options);
    p.pass(b.at(T0));
    b.host.late.store(false, Ordering::SeqCst);
    assert_eq!(b.state(&row.id), Some(State::Waiting));
    assert_eq!(b.host.is(&row.id), Landed::Queued);
    b.row(&row.id).unwrap()
}

fn piped_row(b: &Bench, p: &mut Postman) -> Row {
    b.host.working.store(true, Ordering::SeqCst);
    b.host.in_flight.store(true, Ordering::SeqCst);
    let row = b.send("on the pipe", None);
    p.pass(b.at(T0));
    b.host.in_flight.store(false, Ordering::SeqCst);
    assert_eq!(b.state(&row.id), Some(State::Waiting));
    assert_eq!(b.host.is(&row.id), Landed::No, "no line is written yet");
    row
}

fn taken_back(b: &Bench) -> Vec<String> {
    b.host.taken_back.lock().unwrap().clone()
}

fn asked_back(b: &Bench) -> usize {
    b.host.asked_back.lock().unwrap().len()
}

#[test]
fn a_row_records_that_it_was_handed_over_and_an_edit_in_the_store_keeps_it() {
    let (b, mut p) = bench();
    let fresh = b.send("fresh", None);
    assert!(!b.row(&fresh.id).unwrap().handed);
    b.outbox.store().remove(&fresh.id).unwrap();
    let row = piped_row(&b, &mut p);
    assert!(b.row(&row.id).unwrap().handed);
    let store = b.outbox.store();
    store.edit_from(&row.id, "edited", None, T0 + 1).unwrap();
    let edited = b.row(&row.id).unwrap();
    assert_eq!((edited.state, edited.tries), (State::Queued, 0));
    assert!(edited.handed, "the send attempt is still on record");
}

#[test]
fn a_prompt_still_on_the_pipe_is_taken_back_through_the_host() {
    let (b, mut p) = bench();
    let row = piped_row(&b, &mut p);
    assert_eq!(
        b.outbox.take_back_latest(SESSION).unwrap(),
        json!({"taken": true})
    );
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    assert_eq!(b.host.is(&row.id), Landed::Dropped);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_prompt_on_the_pipe_that_starts_a_turn_is_refused_not_deleted() {
    let (b, mut p) = bench();
    let row = piped_row(&b, &mut p);
    b.host.working.store(false, Ordering::SeqCst);
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, DELIVERED);
    assert_eq!(b.state(&row.id), Some(State::Waiting));
    assert!(taken_back(&b).is_empty());
}

#[test]
fn a_take_back_while_the_postman_sends_the_row_is_refused_as_being_sent() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("racing", None);
    let (inside_tx, inside_rx) = channel();
    let (go_tx, go_rx) = channel::<()>();
    *b.host.inside_prompt.lock().unwrap() = Some(Box::new(move || {
        inside_tx.send(()).unwrap();
        go_rx.recv_timeout(LONG).unwrap();
    }));
    let now = b.at(T0);
    std::thread::scope(|scope| {
        let sender = scope.spawn(|| {
            p.pass(now);
        });
        inside_rx.recv_timeout(LONG).unwrap();
        let e = b.outbox.take_back_latest(SESSION).unwrap_err();
        assert_eq!(e.message, BEING_SENT);
        let e = b
            .call(ops::OUTBOX_REMOVE, json!({"id": row.id}))
            .unwrap_err();
        assert_eq!(e.message, BEING_SENT);
        assert_eq!(b.state(&row.id), Some(State::Sending));
        go_tx.send(()).unwrap();
        sender.join().unwrap();
    });
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    assert_eq!(asked_back(&b), 0);
    b.outbox.take_back_latest(SESSION).unwrap();
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_take_back_never_passes_over_the_newest_row_while_it_is_being_sent() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let first = b.send("first", None);
    p.pass(b.at(T0));
    let second = b.send("second", None);
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.state(&first.id), Some(State::InQueue));
    let store = b.outbox.store();
    let from = [State::Queued];
    assert!(store
        .set_state(&second.id, &from, State::Sending, None, None, T0)
        .unwrap());
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, BEING_SENT);
    assert_eq!(b.state(&first.id), Some(State::InQueue));
    assert_eq!(b.state(&second.id), Some(State::Sending));
    assert_eq!(asked_back(&b), 0);
}

#[test]
fn a_take_back_is_refused_at_once_while_the_sender_owns_the_row() {
    let (b, _p) = bench();
    let older = b.send("older", None);
    let row = b.send("mine", None);
    let claim = b.outbox.claim(&row.id, Owner::Gate).expect("free");
    claim.sending();
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, BEING_SENT);
    assert!(b.row(&row.id).is_some());
    assert!(b.row(&older.id).is_some());
    drop(claim);
    b.outbox.take_back_latest(SESSION).unwrap();
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_take_back_waits_out_the_watch_and_the_gate() {
    for owner in [Owner::Watch, Owner::Gate, Owner::TakeBack] {
        let (b, mut p) = bench();
        b.host.working.store(true, Ordering::SeqCst);
        let row = b.send("only", None);
        p.pass(b.at(T0));
        let claim = b.outbox.claim(&row.id, owner).expect("free");
        std::thread::scope(|scope| {
            let taker = scope.spawn(|| b.outbox.take_back_latest(SESSION));
            assert!(b.outbox.until_a_take_back_waits(LONG));
            assert_eq!(b.state(&row.id), Some(State::InQueue));
            drop(claim);
            assert_eq!(taker.join().unwrap().unwrap(), json!({"taken": true}));
        });
        assert_eq!(b.row(&row.id), None);
    }
}

#[test]
fn a_take_back_waiting_on_the_gate_is_refused_when_the_gate_goes_on_to_send() {
    let (b, _p) = bench();
    let row = b.send("only", None);
    let claim = b.outbox.claim(&row.id, Owner::Gate).expect("free");
    std::thread::scope(|scope| {
        let taker = scope.spawn(|| b.outbox.take_back_latest(SESSION));
        assert!(b.outbox.until_a_take_back_waits(LONG));
        claim.sending();
        assert_eq!(taker.join().unwrap().unwrap_err().message, BEING_SENT);
    });
    assert!(b.row(&row.id).is_some());
}

#[test]
fn a_wait_that_runs_out_says_where_the_row_is_and_a_row_that_went_is_no_error() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("only", None);
    p.pass(b.at(T0));
    let claim = b.outbox.claim(&row.id, Owner::Watch).expect("free");
    let e = b.outbox.claim_within(&row.id, Duration::ZERO).err();
    assert_eq!(e.map(|e| e.message), Some(IN_QUEUE.to_string()));
    b.outbox.store().delete(&row.id).unwrap();
    assert!(matches!(
        b.outbox.claim_within(&row.id, Duration::ZERO),
        Ok(None)
    ));
    drop(claim);
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, "nothing is queued");
    let waiting = b.send("not sent", None);
    let _claim = b.outbox.claim(&waiting.id, Owner::Watch).expect("free");
    let e = b.outbox.claim_within(&waiting.id, Duration::ZERO).err();
    assert_eq!(e.map(|e| e.message), Some(BUSY.to_string()));
}

#[test]
fn the_postman_leaves_a_row_a_take_back_owns() {
    let (b, mut p) = bench();
    let row = b.send("mine", None);
    let claim = b.outbox.claim(&row.id, Owner::TakeBack).expect("free");
    p.pass(b.at(T0));
    assert_eq!(b.host.calls(), 0);
    assert_eq!(b.state(&row.id), Some(State::Queued));
    drop(claim);
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.host.calls(), 1);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn the_watch_leaves_a_row_a_take_back_owns() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("mine", None);
    p.pass(b.at(T0));
    b.host.set(&row.id, Landed::Taken);
    let claim = b.outbox.claim(&row.id, Owner::TakeBack).expect("free");
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    drop(claim);
    p.pass(b.at(T0 + 2 * TICK_MS));
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_row_that_moved_under_the_host_call_is_not_deleted() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    let (ops, id) = (b.outbox.clone(), row.id.clone());
    *b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
        let from = [State::Waiting];
        let moved = ops
            .store()
            .set_state(&id, &from, State::Sending, None, None, T0);
        assert_eq!(moved, Ok(true));
    }));
    let e = b.outbox.take_back_latest(SESSION).unwrap_err();
    assert_eq!(e.message, BEING_SENT);
    assert_eq!(b.state(&row.id), Some(State::Sending));
}

#[test]
fn removing_a_waiting_row_the_host_holds_goes_through_the_host() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    let done = b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})).unwrap();
    assert_eq!(done, json!({"removed": true}));
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn removing_a_waiting_row_the_host_took_is_refused_not_deleted() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    b.host.set(&row.id, Landed::Taken);
    let e = b
        .call(ops::OUTBOX_REMOVE, json!({"id": row.id}))
        .unwrap_err();
    assert_eq!(e.message, DELIVERED);
    assert_eq!(b.state(&row.id), Some(State::Waiting));
}

#[test]
fn unsaying_a_waiting_row_the_host_holds_goes_through_the_host() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, Some(json!({"by": ME})));
    let _who = bind_identity(Some(verified(ME)));
    let done = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap();
    assert_eq!(done, json!({"unsaid": true}));
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn unsaying_a_waiting_row_the_host_took_is_refused_not_deleted() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, Some(json!({"by": ME})));
    b.host.set(&row.id, Landed::Taken);
    let e = b.outbox.unsay_row(&row).unwrap_err();
    assert_eq!(e.message, DELIVERED);
    assert_eq!(b.state(&row.id), Some(State::Waiting));
}

#[test]
fn a_parked_row_the_host_took_is_removed_but_never_unsaid() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, Some(json!({"by": ME})));
    b.host.set(&row.id, Landed::Taken);
    let store = b.outbox.store();
    let from = [State::Waiting];
    assert!(store
        .set_state(&row.id, &from, State::Box, None, None, T0)
        .unwrap());
    let parked = b.row(&row.id).unwrap();
    assert_eq!(b.outbox.unsay_row(&parked).unwrap_err().message, DELIVERED);
    assert!(b.row(&row.id).is_some());
    b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})).unwrap();
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn an_edit_takes_the_old_text_back_from_the_host_first() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    b.call(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "new"}))
        .unwrap();
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    let edited = b.row(&row.id).unwrap();
    assert_eq!(edited.text, "new");
    assert_eq!(edited.state, State::Queued);
    assert!(!edited.handed, "the host gave the old text back");
    b.outbox.take_back_latest(SESSION).unwrap();
    assert_eq!(asked_back(&b), 1, "a row never handed over goes locally");
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn an_edit_is_refused_once_the_host_took_the_old_text() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    b.host.set(&row.id, Landed::Taken);
    let e = b
        .call(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "new"}))
        .unwrap_err();
    assert_eq!(e.message, DELIVERED);
    let kept = b.row(&row.id).unwrap();
    assert_eq!((kept.text.as_str(), kept.state), ("late", State::Waiting));
}

#[test]
fn a_row_edited_in_the_store_after_a_send_is_still_judged_by_its_record() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    let store = b.outbox.store();
    store.edit_from(&row.id, "edited", None, T0 + 1).unwrap();
    assert_eq!(b.state(&row.id), Some(State::Queued));
    b.outbox.take_back_latest(SESSION).unwrap();
    assert_eq!(taken_back(&b), vec![row.id.clone()]);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn an_edit_clears_the_record_even_when_the_row_changed_under_the_host_call() {
    let (b, mut p) = bench();
    let row = late_row(&b, &mut p, None);
    let (ops, id) = (b.outbox.clone(), row.id.clone());
    *b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
        let touch = format!("UPDATE outbox SET updated_ms = updated_ms + 1 WHERE id = '{id}'");
        ops.store().run_sql_for_tests(&touch);
    }));
    b.call(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "new"}))
        .unwrap();
    let edited = b.row(&row.id).unwrap();
    assert_eq!(edited.text, "new");
    assert!(!edited.handed, "the host gave the old text back");
}
