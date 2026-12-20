use crate::delivery_train::rig_tests::{landing_rig as rig, pull, Rig, MAIN};
use notchling_engine::delivery::train::store;

fn tested(tag: &str, numbers: &[u64]) -> Rig {
    let ready: Vec<_> = numbers.iter().map(|n| pull(*n)).collect();
    let rig = rig(tag, ready, 3);
    let first = rig.tick();
    assert_eq!(first.position, "testing");
    rig
}

fn kept(rig: &Rig) -> notchling_engine::delivery::train::machine::State {
    store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state")
}

#[test]
fn when_every_member_is_still_good_the_batch_lands_after_a_recheck() {
    let rig = tested("when_every_member_is_still_good_the_batc", &[1, 2, 3]);
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(report.position, "idle");
    assert_eq!(rig.main(), "cand1");
    assert!(rig.host.with(|s| s.rechecks) >= 1);
    assert!(rig.host.with(|s| s.ejected.is_empty()));
    assert_eq!(kept(&rig).landed, 3);
}

#[test]
fn a_head_that_moved_after_the_test_stops_the_landing_and_sends_that_pull_back() {
    let rig = tested("a_head_that_moved_after_the_test_stops_t", &[1, 2, 3]);
    rig.host.with(|s| {
        if let Some(p) = s.ready.iter_mut().find(|p| p.number == 2) {
            p.head = "h2-new".into();
        }
    });
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(report.position, "idle");
    assert_eq!(rig.main(), MAIN);
    assert!(rig.host.with(|s| s.landed.is_empty()));
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 2);
    assert!(ejected[0].reason.contains("head moved"));
    let state = kept(&rig);
    assert_eq!(state.landed, 0);
    assert!(state.last.as_deref().is_some_and(|l| l.contains("#2")));
}

#[test]
fn the_rest_of_the_batch_is_rebuilt_and_lands_without_the_pull_that_moved() {
    let rig = tested("the_rest_of_the_batch_is_rebuilt_and_lan", &[1, 2, 3]);
    rig.host.with(|s| {
        if let Some(p) = s.ready.iter_mut().find(|p| p.number == 2) {
            p.head = "h2-new".into();
        }
    });
    rig.tick();
    let rounds = rig.settle(10);
    assert!(rounds < 10);
    let built = rig.host.with(|s| s.built.clone());
    let mut landed: Vec<u64> = rig
        .host
        .with(|s| s.landed.clone())
        .iter()
        .flat_map(|(_, tested)| built[tested].clone())
        .collect();
    landed.sort_unstable();
    assert_eq!(landed, vec![1, 3]);
}

#[test]
fn a_dismissed_approval_stops_the_landing_and_a_new_approval_brings_the_pull_back() {
    let rig = tested("a_dismissed_approval_stops_the_landing_a", &[1, 2]);
    rig.host.with(|s| {
        if let Some(p) = s.ready.iter_mut().find(|p| p.number == 2) {
            p.approved_at_head = false;
        }
    });
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert_eq!(rig.main(), MAIN);
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert!(ejected[0].reason.contains("approval is gone"));
    assert!(kept(&rig).ejected.is_empty());
    rig.host.with(|s| s.ready.push(pull(2)));
    rig.settle(10);
    assert_eq!(rig.host.with(|s| s.landed.len()), 2);
    let built = rig.host.with(|s| s.built.clone());
    assert_eq!(built[&rig.main()], vec![2]);
}

#[test]
fn changes_requested_mid_train_stops_the_landing() {
    let rig = tested("changes_requested_mid_train_stops_the_la", &[1, 2]);
    rig.host.with(|s| s.vetoed.insert(1));
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert_eq!(rig.main(), MAIN);
    assert!(rig.host.with(|s| s.landed.is_empty()));
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 1);
    assert!(ejected[0].reason.contains("changes were requested"));
}

#[test]
fn a_pull_that_no_longer_merges_stops_the_landing() {
    let rig = tested("a_pull_that_no_longer_merges_stops_the_l", &[1, 2]);
    rig.host.with(|s| s.mergeless.insert(2));
    rig.tick();
    assert_eq!(rig.main(), MAIN);
    assert_eq!(rig.host.with(|s| s.ejected[0].number), 2);
}

#[test]
fn a_pull_that_was_closed_while_testing_never_lands() {
    let rig = tested("a_pull_that_was_closed_while_testing_nev", &[1]);
    rig.host.with(|s| s.ready.clear());
    rig.tick();
    assert_eq!(rig.main(), MAIN);
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(rig.host.with(|s| s.ejected.len()), 1);
}

#[test]
fn a_host_that_cannot_recheck_stops_the_cycle_and_main_never_moves() {
    let rig = tested("a_host_that_cannot_recheck_stops_the_cyc", &[1, 2]);
    rig.host.with(|s| s.recheck_down = true);
    let report = rig.tick();
    assert!(report.error.is_some());
    assert_eq!(rig.main(), MAIN);
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(kept(&rig).position(), "landing");
    rig.host.with(|s| s.recheck_down = false);
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(rig.main(), "cand1");
}

#[test]
fn a_change_made_just_before_the_recheck_is_the_one_it_acts_on() {
    let rig = tested("a_change_made_just_before_the_recheck_is", &[1]);
    rig.host.with(|s| {
        s.before_land = Some(Box::new(|s| {
            s.vetoed.insert(1);
        }))
    });
    rig.tick();
    assert_eq!(rig.main(), MAIN);
    assert_eq!(rig.host.with(|s| s.rechecks), 1);
}
