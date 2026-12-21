use super::queue::{order, queue, select, Holds, Sizing};
use super::support::{cfg, pull};
use super::types::ReadyPull;
use std::collections::{BTreeMap, BTreeSet};

fn numbers(pulls: &[ReadyPull]) -> Vec<u64> {
    pulls.iter().map(|p| p.number).collect()
}

fn picked(pulls: &[ReadyPull], size: u32) -> Vec<u64> {
    select(pulls, size).iter().map(|m| m.number).collect()
}

#[test]
fn the_order_is_ready_time_then_number() {
    let mut a = pull(3);
    a.ready_at = 10;
    let mut b = pull(1);
    b.ready_at = 10;
    let mut c = pull(2);
    c.ready_at = 5;
    let out = order(&[a, b, c], &BTreeSet::new());
    assert_eq!(numbers(&out), vec![2, 1, 3]);
}

#[test]
fn priority_goes_first_by_label_or_by_set() {
    let mut late = pull(2);
    late.ready_at = 900;
    late.priority = true;
    let mut later = pull(3);
    later.ready_at = 800;
    let mut early = pull(1);
    early.ready_at = 1;
    let set = BTreeSet::from([3]);
    let out = order(&[early, late, later], &set);
    assert_eq!(numbers(&out), vec![3, 2, 1]);
}

#[test]
fn the_order_is_the_same_whatever_the_input_order() {
    let forward: Vec<ReadyPull> = (1..=5).map(pull).collect();
    let mut backward = forward.clone();
    backward.reverse();
    let none = BTreeSet::new();
    assert_eq!(order(&forward, &none), order(&backward, &none));
}

#[test]
fn the_queue_drops_ineligible_held_and_ejected_pulls() {
    let mut draft = pull(1);
    draft.draft = true;
    let held = pull(2);
    let ok = pull(3);
    let ejected_same = pull(4);
    let mut ejected_new = pull(5);
    ejected_new.head = "fresh".into();
    let ok_later = pull(6);
    let mut holds = Holds::default();
    holds.prs.insert(2, "wait".into());
    let ejected = BTreeMap::from([(4, "h4".to_string()), (5, "h5".to_string())]);
    let pulls = [draft, held, ok, ejected_same, ejected_new, ok_later];
    let out = queue(&pulls, &holds, &ejected, &BTreeSet::new());
    assert_eq!(numbers(&out), vec![3, 5, 6]);
}

#[test]
fn a_project_hold_empties_the_queue() {
    let holds = Holds {
        project: Some("freeze".into()),
        prs: BTreeMap::new(),
    };
    let pulls = [pull(1), pull(2)];
    let out = queue(&pulls, &holds, &BTreeMap::new(), &BTreeSet::new());
    assert!(out.is_empty());
}

#[test]
fn holds_know_what_is_held() {
    let mut holds = Holds::default();
    assert!(!holds.is_held(1));
    holds.prs.insert(1, "wait".into());
    assert!(holds.is_held(1));
    assert!(!holds.is_held(2));
    holds.project = Some("freeze".into());
    assert!(holds.is_held(2));
}

#[test]
fn sizing_starts_at_the_configured_batch() {
    let sizing = Sizing::start(&cfg(3, 6));
    assert_eq!(sizing, Sizing { size: 3, clean: 0 });
}

#[test]
fn the_effective_size_is_clamped() {
    let c = cfg(3, 6);
    assert_eq!(Sizing { size: 10, clean: 0 }.effective(&c), 6);
    assert_eq!(Sizing { size: 0, clean: 0 }.effective(&c), 1);
    assert_eq!(Sizing { size: 4, clean: 0 }.effective(&c), 4);
}

#[test]
fn five_clean_landings_grow_the_batch_by_two() {
    let c = cfg(2, 5);
    let mut sizing = Sizing::start(&c);
    for _ in 0..4 {
        sizing.landed_clean(&c);
    }
    assert_eq!(sizing, Sizing { size: 2, clean: 4 });
    sizing.landed_clean(&c);
    assert_eq!(sizing, Sizing { size: 4, clean: 0 });
    for _ in 0..5 {
        sizing.landed_clean(&c);
    }
    assert_eq!(sizing, Sizing { size: 5, clean: 0 });
}

#[test]
fn an_eject_or_a_failure_halves_the_batch() {
    let mut sizing = Sizing { size: 7, clean: 3 };
    sizing.ejected();
    assert_eq!(sizing, Sizing { size: 3, clean: 0 });
    sizing.clean = 2;
    sizing.failed();
    assert_eq!(sizing, Sizing { size: 1, clean: 0 });
    sizing.ejected();
    assert_eq!(sizing, Sizing { size: 1, clean: 0 });
}

#[test]
fn select_of_an_empty_queue_is_empty() {
    assert!(select(&[], 4).is_empty());
}

#[test]
fn select_takes_up_to_the_size() {
    let line: Vec<ReadyPull> = (1..=4).map(pull).collect();
    assert_eq!(picked(&line, 2), vec![1, 2]);
    assert_eq!(picked(&line, 9), vec![1, 2, 3, 4]);
    assert_eq!(picked(&line, 0), vec![1]);
}

#[test]
fn an_alone_pull_at_the_front_goes_solo() {
    let mut line: Vec<ReadyPull> = (1..=3).map(pull).collect();
    line[0].alone = true;
    assert_eq!(picked(&line, 3), vec![1]);
}

#[test]
fn an_alone_pull_in_the_middle_waits_for_a_later_cycle() {
    let mut line: Vec<ReadyPull> = (1..=4).map(pull).collect();
    line[2].alone = true;
    assert_eq!(picked(&line, 4), vec![1, 2]);
    let rest = line.split_off(2);
    assert_eq!(picked(&rest, 4), vec![3]);
}
