use super::*;
use std::sync::Barrier;

fn is_idle(state: &State) -> bool {
    matches!(state.gate().phase, Phase::Idle)
}

#[test]
fn a_claim_after_close_is_refused() {
    let state = State::default();
    state.close();
    assert!(state.claim().is_none());
    assert!(state.claim_when(|| true).is_none());
    assert!(state.is_closed());
}

#[test]
fn a_close_after_a_claim_cancels_that_turn() {
    let state = State::default();
    let flag = state.claim().unwrap();
    assert!(!flag.load(Ordering::SeqCst));
    state.close();
    assert!(flag.load(Ordering::SeqCst));
    state.release();
    assert!(state.claim().is_none());
}

#[test]
fn a_cancel_lands_on_a_claimed_turn_and_on_a_running_one() {
    let state = State::default();
    let claimed = state.claim().unwrap();
    state.cancel();
    assert!(claimed.load(Ordering::SeqCst));
    state.begin();
    state.release();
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
    state.release();
    let second = state.claim().unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
}

#[test]
fn a_claim_with_nothing_pending_leaves_the_state_idle_for_a_prompt() {
    let state = State::default();
    let asked = std::cell::Cell::new(false);
    let none = state.claim_when(|| {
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
    assert!(state.claim_when(|| true).is_none());
}
