use super::*;
use std::sync::Barrier;

fn is_idle(state: &State) -> bool {
    matches!(state.gate().phase, Phase::Idle)
}

fn claim_when(state: &State, ready: impl FnOnce() -> bool) -> Option<Arc<AtomicBool>> {
    let pending = state.free(&state.gate()) && ready();
    state.next(&mut state.gate(), pending);
    state.begin_queued()
}

fn release(state: &State) {
    state.finish(|| false, |_| {});
}

#[test]
fn a_claim_after_close_is_refused() {
    let state = State::default();
    state.close();
    assert!(state.claim().is_none());
    assert!(claim_when(&state, || true).is_none());
    assert!(state.is_closed());
}

#[test]
fn a_close_after_a_claim_cancels_that_turn() {
    let state = State::default();
    let flag = state.claim().unwrap();
    assert!(!flag.load(Ordering::SeqCst));
    state.close();
    assert!(flag.load(Ordering::SeqCst));
    release(&state);
    assert!(state.claim().is_none());
}

#[test]
fn a_cancel_lands_on_a_claimed_turn_and_on_a_running_one() {
    let state = State::default();
    let claimed = state.claim().unwrap();
    state.cancel();
    assert!(claimed.load(Ordering::SeqCst));
    state.begin();
    release(&state);
    let running = state.claim().unwrap();
    state.begin();
    state.cancel();
    assert!(running.load(Ordering::SeqCst));
    assert!(!state.is_closed());
}

#[test]
fn a_cancel_with_no_turn_is_forgotten() {
    let state = State::default();
    state.cancel();
    let flag = state.claim().unwrap();
    assert!(!flag.load(Ordering::SeqCst));
}

#[test]
fn one_turn_at_a_time_until_it_is_released() {
    let state = State::default();
    let first = state.claim().unwrap();
    assert!(state.claim().is_none());
    state.begin();
    assert!(state.claim().is_none());
    release(&state);
    let second = state.claim().unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
}

#[test]
fn a_claim_with_nothing_pending_leaves_the_state_idle_for_a_prompt() {
    let state = State::default();
    let asked = std::cell::Cell::new(false);
    let none = claim_when(&state, || {
        asked.set(true);
        false
    });
    assert!(none.is_none());
    assert!(asked.get());
    assert!(is_idle(&state));
    assert!(state.claim().is_some());
}

#[test]
fn a_close_racing_a_claim_never_leaves_a_live_uncancelled_turn() {
    for _ in 0..500 {
        let state = Arc::new(State::default());
        let barrier = Arc::new(Barrier::new(2));
        let claimer = {
            let (state, barrier) = (state.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                state.claim()
            })
        };
        barrier.wait();
        state.close();
        let claimed = claimer.join().unwrap();
        if let Some(flag) = claimed {
            assert!(flag.load(Ordering::SeqCst));
        }
    }
}

#[test]
fn a_duplicate_names_its_id_only_once_it_has_one() {
    assert_eq!(duplicate("u3"), json!({"duplicate": true, "id": "u3"}));
    assert_eq!(duplicate(""), json!({"duplicate": true}));
}

#[test]
fn a_process_signal_closes_the_state_at_once() {
    let signal = Arc::new(AtomicBool::new(false));
    let state = State {
        signal: signal.clone(),
        ..State::default()
    };
    assert!(!state.is_closed());
    signal.store(true, Ordering::SeqCst);
    assert!(state.is_closed());
    assert!(state.claim().is_none());
    assert!(claim_when(&state, || true).is_none());
}

#[test]
fn a_turn_that_ends_with_mail_waiting_starts_the_next_without_going_idle() {
    let state = State::default();
    state.claim().unwrap();
    state.begin();
    let mut told = None;
    state.finish(|| true, |starts| told = Some(starts));
    assert_eq!(told, Some(true));
    assert!(!is_idle(&state));
    assert!(
        state.claim().is_none(),
        "no prompt slips in between the turns"
    );
    assert!(state.begin_queued().is_some());
    state.finish(|| false, |starts| told = Some(starts));
    assert_eq!(told, Some(false));
    assert!(is_idle(&state));
}

#[test]
fn mail_put_while_idle_starts_its_turn_and_mail_put_during_a_turn_waits() {
    let state = State::default();
    let mut starts = Vec::new();
    let id = state.queue(|| "q1", |id, s| starts.push((*id, s)));
    assert_eq!(id, Some("q1"));
    state.queue(|| "q2", |id, s| starts.push((*id, s)));
    assert_eq!(starts, [("q1", true), ("q2", false)]);
    assert!(state.claim().is_none());
    assert!(state.begin_queued().is_some());
    assert!(state.begin_queued().is_none());
}

#[test]
fn mail_put_after_the_state_closed_is_not_taken() {
    let state = State::default();
    state.close();
    let (mut put, mut told) = (false, false);
    let _ = state.queue(|| put = true, |_, _| told = true);
    assert!(!put, "nothing is queued once the session is closing");
    assert!(!told, "and nothing is acknowledged");
}

#[test]
fn a_cancel_reaches_a_queued_turn_and_mail_put_after_close_starts_none() {
    let state = State::default();
    let mut started = false;
    state.queue(|| (), |_, s| started = s);
    assert!(started);
    state.cancel();
    let flag = state.begin_queued().unwrap();
    assert!(flag.load(Ordering::SeqCst));
    release(&state);
    state.close();
    let taken = state.queue(|| (), |_, s| started = s);
    assert!(taken.is_none());
    assert!(state.begin_queued().is_none());
}

#[test]
fn a_message_no_host_ran_is_lost_and_its_outbox_id_is_free_again() {
    let line = |text: &str| -> Record {
        let full = text.replace(r#"{"t""#, r#"{"v":1,"ts":1,"t""#);
        serde_json::from_str(&full).unwrap()
    };
    let records = [
        line(
            r#"{"t":"queued","id":"q1","text":"a","delivery":"queue","source":"chat","outbox":"ob-1"}"#,
        ),
        line(r#"{"t":"user","id":"q1","text":"a","source":"chat","outbox":"ob-1"}"#),
        line(
            r#"{"t":"queued","id":"q2","text":"b","delivery":"queue","source":"chat","outbox":"ob-2"}"#,
        ),
        line(r#"{"t":"dropped","id":"q2","reason":"taken_back"}"#),
        line(
            r#"{"t":"queued","id":"q3","text":"c","delivery":"steer","source":"chat","outbox":"ob-3"}"#,
        ),
        line(r#"{"t":"queued","id":"q4","text":"d","delivery":"queue","source":"chat"}"#),
    ];
    let (seen, lost) = seen_outboxes(&records);
    assert_eq!(lost, ["q3", "q4"]);
    assert_eq!(seen.get("ob-1").map(String::as_str), Some("q1"));
    assert!(!seen.contains_key("ob-2"));
    assert!(!seen.contains_key("ob-3"));
}

#[test]
fn a_lost_message_that_reuses_an_id_keeps_the_delivered_one_known() {
    let line = |text: &str| -> Record {
        let full = text.replace(r#"{"t""#, r#"{"v":1,"ts":1,"t""#);
        serde_json::from_str(&full).unwrap()
    };
    let records = [
        line(
            r#"{"t":"queued","id":"q1","text":"a","delivery":"queue","source":"chat","outbox":"ob-1"}"#,
        ),
        line(r#"{"t":"user","id":"q1","text":"a","source":"chat","outbox":"ob-1"}"#),
        line(
            r#"{"t":"queued","id":"q1","text":"b","delivery":"queue","source":"chat","outbox":"ob-9"}"#,
        ),
    ];
    let (seen, lost) = seen_outboxes(&records);
    assert_eq!(lost, ["q1"]);
    assert_eq!(seen.get("ob-1").map(String::as_str), Some("q1"));
    assert!(!seen.contains_key("ob-9"));
}

#[cfg(unix)]
#[test]
fn a_bound_state_hands_every_turn_the_terminal_flag() {
    let turn = Arc::new(AtomicBool::new(false));
    let state = State::bound(Arc::new(AtomicBool::new(false)), turn.clone());
    let flag = state.claim().unwrap();
    assert!(Arc::ptr_eq(&flag, &turn));
    turn.store(true, Ordering::SeqCst);
    assert!(state.interrupted());
    release(&state);
    assert!(!turn.load(Ordering::SeqCst));
}

#[cfg(unix)]
#[test]
fn a_cancel_from_chat_does_not_outlive_the_turn() {
    let turn = Arc::new(AtomicBool::new(false));
    let state = State::bound(Arc::new(AtomicBool::new(false)), turn.clone());
    state.claim().unwrap();
    state.begin();
    state.cancel();
    assert!(turn.load(Ordering::SeqCst));
    release(&state);
    assert!(!turn.load(Ordering::SeqCst));
    state.cancel();
    assert!(!turn.load(Ordering::SeqCst));
}

#[cfg(unix)]
#[test]
fn a_stale_ctrl_c_does_not_cancel_the_next_turn() {
    let turn = Arc::new(AtomicBool::new(true));
    let state = State::bound(Arc::new(AtomicBool::new(false)), turn.clone());
    let flag = state.claim().unwrap();
    assert!(!flag.load(Ordering::SeqCst));
}
