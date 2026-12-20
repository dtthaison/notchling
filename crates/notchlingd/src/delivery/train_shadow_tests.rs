use crate::bots_loop::Sweep;
use crate::delivery_train::rig_tests::{landing_rig as rig, pull, NOW};
use crate::delivery_train::shadow_pass::EVERY_SECS;
use crate::delivery_train::TrainSweep;
use notchling_engine::delivery::shadow::{self, End};
use std::sync::atomic::Ordering;

#[test]
fn every_pull_the_train_sees_is_recorded_with_what_is_missing() {
    let rig = rig("shadow-seen", vec![pull(1), pull(2)], 3);
    let seen = rig.train.shadow(&rig.repo()).expect("shadow");
    assert_eq!(seen, 2);
    let rows = shadow::entries(rig.tmp.path(), None).expect("rows");
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| !r.would_merge && !r.because.is_empty()));
    assert!(rows
        .iter()
        .all(|r| r.end == End::Open && r.first_seen == NOW));
}

#[test]
fn a_draft_is_not_recorded() {
    let mut draft = pull(1);
    draft.draft = true;
    let rig = rig("shadow-draft", vec![draft], 3);
    assert_eq!(rig.train.shadow(&rig.repo()).expect("shadow"), 0);
    assert!(shadow::entries(rig.tmp.path(), None)
        .expect("rows")
        .is_empty());
}

#[test]
fn a_floor_pull_names_the_person_it_waits_for() {
    let mut floor = pull(1);
    floor.alone = true;
    let rig = rig("shadow-floor", vec![floor, pull(2)], 3);
    rig.train.shadow(&rig.repo()).expect("shadow");
    let rows = shadow::entries(rig.tmp.path(), None).expect("rows");
    let one = rows.iter().find(|r| r.pull == 1).expect("one");
    let two = rows.iter().find(|r| r.pull == 2).expect("two");
    assert!(one.because.len() > two.because.len());
}

#[test]
fn what_the_maintainer_did_is_recorded_once_a_pull_leaves_the_list() {
    let rig = rig("shadow-end", vec![pull(1), pull(2), pull(3)], 3);
    rig.train.shadow(&rig.repo()).expect("first");
    rig.host.with(|s| {
        s.ready.retain(|p| p.number == 3);
        s.ends.insert(1, End::Merged);
        s.ends.insert(2, End::Closed);
    });
    rig.clock.fetch_add(EVERY_SECS, Ordering::SeqCst);
    rig.train.shadow(&rig.repo()).expect("second");
    let rows = shadow::entries(rig.tmp.path(), None).expect("rows");
    let end = |n: u64| rows.iter().find(|r| r.pull == n).expect("row").end;
    assert_eq!(end(1), End::Merged);
    assert_eq!(end(2), End::Closed);
    assert_eq!(end(3), End::Open);
}

#[test]
fn a_pull_that_left_the_list_but_is_still_open_stays_open() {
    let rig = rig("shadow-open", vec![pull(1)], 3);
    rig.train.shadow(&rig.repo()).expect("first");
    rig.host.with(|s| s.ready.clear());
    rig.clock.fetch_add(EVERY_SECS, Ordering::SeqCst);
    rig.train.shadow(&rig.repo()).expect("second");
    let rows = shadow::entries(rig.tmp.path(), None).expect("rows");
    assert_eq!(rows[0].end, End::Open);
}

#[test]
fn the_pass_runs_at_most_once_in_ten_minutes() {
    let rig = rig("shadow-rate", vec![pull(1)], 3);
    let pulls = vec![pull(1)];
    assert_eq!(
        rig.train
            .shadow_with(&rig.repo(), "m", &pulls)
            .expect("first"),
        1
    );
    assert_eq!(
        rig.train
            .shadow_with(&rig.repo(), "m", &pulls)
            .expect("again"),
        0
    );
}

#[test]
fn a_sweep_with_the_train_off_reads_nothing_and_records_nothing() {
    let rig = rig("shadow-sweep", vec![pull(1)], 3);
    assert!(!rig.train.switch().is_on());
    TrainSweep::new(rig.train.clone()).sweep(0);
    assert_eq!(rig.host.with(|s| s.calls), 0);
    assert!(shadow::entries(rig.tmp.path(), None)
        .expect("rows")
        .is_empty());
    assert!(rig.host.with(|s| s.landed.is_empty() && s.built.is_empty()));
}

#[test]
fn a_cycle_with_the_train_on_records_and_reads_main_and_the_list_once() {
    let rig = rig("shadow-cycle", vec![pull(1)], 3);
    rig.train.switch().set(true);
    rig.train.tick(&rig.repo());
    assert_eq!(
        shadow::entries(rig.tmp.path(), None).expect("rows").len(),
        1
    );
    let reads = rig.host.with(|s| s.calls);
    assert!(reads >= 2);
}

#[test]
fn a_pull_nobody_approved_still_gets_its_checks_and_floor_facts() {
    let mut open = pull(1);
    open.approved_at_head = false;
    open.alone = true;
    let rig = rig("shadow-unapproved", vec![open.clone()], 3);
    rig.train
        .shadow_with(&rig.repo(), "m", &[open])
        .expect("shadow");
    let rows = shadow::entries(rig.tmp.path(), None).expect("rows");
    assert!(!rows[0].would_merge);
    assert!(rows[0]
        .because
        .iter()
        .any(|line| line.ends_with("missing: no record")));
}
