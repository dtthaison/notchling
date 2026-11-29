use super::*;

const PULLS: &str = include_str!("../../tests/fixtures/github/pulls.json");

fn repo() -> Repo {
    Repo::parse("octo/hello").unwrap()
}

fn pulls() -> Vec<Pull> {
    super::wire::pulls(PULLS).unwrap()
}

fn numbers(list: &[Pull]) -> Vec<u64> {
    list.iter().map(|p| p.number).collect()
}

#[test]
fn every_pull_is_new_the_first_time() {
    let mut state = PollState::new();
    assert_eq!(
        numbers(&state.take_new_heads(&repo(), &pulls())),
        vec![12, 13, 14]
    );
}

#[test]
fn a_head_is_reported_once() {
    let mut state = PollState::new();
    state.take_new_heads(&repo(), &pulls());
    assert!(state.take_new_heads(&repo(), &pulls()).is_empty());
}

#[test]
fn a_new_head_on_the_same_pull_is_reported() {
    let mut state = PollState::new();
    state.take_new_heads(&repo(), &pulls());
    let mut next = pulls();
    next[0].head_sha = "4".repeat(40);
    assert_eq!(numbers(&state.take_new_heads(&repo(), &next)), vec![12]);
    assert_eq!(state.last_head(&repo(), 12), Some("4".repeat(40).as_str()));
}

#[test]
fn state_survives_a_restart() {
    let mut state = PollState::new();
    state.take_new_heads(&repo(), &pulls());
    let saved = state.to_json();
    let mut reloaded = PollState::from_json(&saved);
    assert_eq!(reloaded, state);
    assert!(reloaded.take_new_heads(&repo(), &pulls()).is_empty());
}

#[test]
fn peeking_does_not_consume() {
    let state = PollState::new();
    assert_eq!(state.new_heads(&repo(), &pulls()).len(), 3);
    assert_eq!(state.new_heads(&repo(), &pulls()).len(), 3);
}

#[test]
fn marking_one_pull_leaves_the_others_pending() {
    let mut state = PollState::new();
    let all = pulls();
    state.mark(&repo(), 12, &all[0].head_sha);
    assert_eq!(numbers(&state.new_heads(&repo(), &all)), vec![13, 14]);
}

#[test]
fn repositories_do_not_share_state() {
    let mut state = PollState::new();
    state.take_new_heads(&repo(), &pulls());
    let other = Repo::parse("octo/other").unwrap();
    assert_eq!(state.new_heads(&other, &pulls()).len(), 3);
}

#[test]
fn closed_pulls_are_forgotten() {
    let mut state = PollState::new();
    let all = pulls();
    state.take_new_heads(&repo(), &all);
    state.forget_closed(&repo(), &all[..1]);
    assert_eq!(state.last_head(&repo(), 13), None);
    assert!(state.last_head(&repo(), 12).is_some());
    state.forget_closed(&repo(), &[]);
    assert_eq!(state, PollState::new());
}

#[test]
fn unreadable_state_starts_empty() {
    assert_eq!(PollState::from_json("not json"), PollState::new());
    assert_eq!(PollState::from_json("{}"), PollState::new());
}
