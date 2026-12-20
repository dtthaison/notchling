use crate::bots_loop::Sweep;
use crate::delivery_train::rig_tests::{config_text_at, landing_rig as rig, pull, MAIN};
use crate::delivery_train::TrainSweep;
use notchling_engine::delivery::train::machine::Phase;
use notchling_engine::delivery::train::store;

#[test]
fn the_switch_is_off_and_a_sweep_does_nothing() {
    let rig = rig("off", vec![pull(1)], 3);
    assert!(!rig.train.switch().is_on());
    TrainSweep::new(rig.train.clone()).sweep(0);
    assert!(rig.host.with(|s| s.built.is_empty() && s.landed.is_empty()));
}

#[test]
fn a_sweep_steps_every_project_once_the_switch_is_on() {
    let rig = rig("on", vec![pull(1)], 3);
    rig.train.switch().set(true);
    TrainSweep::new(rig.train.clone()).sweep(0);
    assert!(rig.host.with(|s| s.calls) > 0);
}

#[test]
fn a_ready_batch_is_tested_then_main_moves_to_the_tested_commit() {
    let rig = rig("happy", vec![pull(1), pull(2), pull(3)], 3);
    let first = rig.tick();
    assert_eq!(first.position, "testing");
    assert_eq!(rig.main(), MAIN);
    let second = rig.tick();
    assert_eq!(second.error, None);
    assert_eq!(second.position, "idle");
    let landed = rig.host.with(|s| s.landed.clone());
    assert_eq!(landed, vec![(MAIN.to_string(), "cand1".to_string())]);
    assert_eq!(rig.main(), "cand1");
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    assert_eq!(kept.landed, 3);
}

#[test]
fn a_switch_revoked_after_the_gate_was_posted_stops_the_landing() {
    let rig = rig("revoked", vec![pull(1), pull(2)], 3);
    let first = rig.tick();
    assert_eq!(first.position, "testing");
    rig.train.merge_switch("octo/hello").set(false);
    let second = rig.tick();
    assert_eq!(second.position, "idle");
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(rig.main(), MAIN);
    rig.train.merge_switch("octo/hello").set(true);
    rig.settle(10);
    assert_eq!(rig.main(), "cand2");
}

#[test]
fn an_ask_level_stops_the_landing_and_nothing_is_built() {
    let rig = rig("ask-level", vec![pull(1)], 3);
    notchling_engine::delivery::autonomy::set_local(
        rig.tmp.path(),
        "octo/hello",
        notchling_engine::delivery::autonomy::Level::Ask,
        None,
        "test",
        1,
    )
    .expect("level");
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert!(rig.host.with(|s| s.built.is_empty() && s.landed.is_empty()));
}

#[test]
fn nothing_unapproved_or_ungated_is_built() {
    let mut a = pull(1);
    a.approved_at_head = false;
    let mut b = pull(2);
    b.gate_ok = false;
    let mut c = pull(3);
    c.checks_green = false;
    let mut d = pull(4);
    d.draft = true;
    let rig = rig("gated", vec![a, b, c, d], 3);
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert!(rig.host.with(|s| s.built.is_empty()));
    assert!(rig.host.with(|s| s.landed.is_empty()));
}

#[test]
fn a_conflicting_pull_is_sent_back_and_the_rest_land() {
    let rig = rig("conflict", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| s.conflicts.insert(1));
    rig.tick();
    rig.tick();
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 1);
    assert_eq!(rig.main(), "cand1");
    assert_eq!(rig.host.with(|s| s.built["cand1"].clone()), vec![2]);
}

#[test]
fn a_breaking_pull_is_found_and_only_a_tested_prefix_lands() {
    for culprit in 1..=5u64 {
        let ready: Vec<_> = (1..=5).map(pull).collect();
        let rig = rig(&format!("bisect{culprit}"), ready, 5);
        rig.host.with(|s| s.culprits.insert(culprit));
        let rounds = rig.settle(40);
        assert!(rounds < 40, "culprit {culprit} did not settle");
        let ejected = rig.host.with(|s| s.ejected.clone());
        assert_eq!(ejected.len(), 1, "culprit {culprit}");
        assert_eq!(ejected[0].number, culprit);
        let landed = rig.host.with(|s| s.landed.clone());
        for (_, sha) in &landed {
            let members = rig.host.with(|s| s.built[sha].clone());
            assert!(!members.contains(&culprit), "culprit {culprit} landed");
        }
        let mut all: Vec<u64> = landed
            .iter()
            .flat_map(|(_, sha)| rig.host.with(|s| s.built[sha].clone()))
            .collect();
        all.sort();
        let wanted: Vec<u64> = (1..=5).filter(|n| *n != culprit).collect();
        assert_eq!(all, wanted, "culprit {culprit}");
        if culprit > 1 {
            let first = rig.host.with(|s| s.built[&landed[0].1].clone());
            assert_eq!(first, (1..culprit).collect::<Vec<u64>>());
        }
    }
}

#[test]
fn a_flake_never_lands_and_goes_to_quarantine_first() {
    let rig = rig("flake", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| s.flaky.insert("cand1".to_string()));
    rig.tick();
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(
        rig.host.with(|s| s.reruns.clone()),
        vec!["cand1".to_string()]
    );
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(rig.main(), MAIN);
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(rig.host.with(|s| s.quarantined.len()), 1);
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    assert!(kept.priority.contains(&900));
    assert!(rig
        .host
        .with(|s| s.landed.iter().all(|(_, sha)| sha != "cand1")));
}

#[test]
fn a_failed_rerun_request_keeps_the_state_so_it_is_asked_again() {
    let rig = rig("rerunfail", vec![pull(1), pull(2)], 3);
    rig.host.with(|s| {
        s.culprits.insert(1);
        s.fail_rerun = true;
    });
    rig.tick();
    let report = rig.tick();
    assert!(report.error.expect("error").contains("re-run"));
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    match kept.phase {
        Phase::Testing(run) => assert!(!run.rerun),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_main_that_moved_is_never_landed_on_and_nobody_is_ejected() {
    let rig = rig("moved", vec![pull(1), pull(2)], 3);
    rig.tick();
    rig.host
        .with(|s| s.moved_on = Some("elsewhere".to_string()));
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert!(rig.host.with(|s| s.ejected.is_empty()));
    assert_eq!(rig.main(), "elsewhere");
}

#[test]
fn a_hold_made_while_testing_stops_the_landing() {
    let rig = rig("held", vec![pull(1), pull(2)], 3);
    rig.tick();
    let mut kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    kept.hold_project("looking at it");
    store::save(rig.tmp.path(), "octo/hello", &kept).expect("save");
    let report = rig.tick();
    assert_eq!(report.position, "idle");
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(rig.main(), MAIN);
}

#[test]
fn a_landing_cut_off_after_the_move_finishes_without_moving_again() {
    let rig = rig("resume", vec![pull(1)], 3);
    rig.tick();
    rig.host.with(|s| s.main = "cand1".to_string());
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert_eq!(report.position, "idle");
    assert!(rig.host.with(|s| s.landed.is_empty()));
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    assert_eq!(kept.landed, 1);
}

#[test]
fn a_missing_or_broken_config_keeps_the_train_off() {
    let rig = rig("noconfig", vec![pull(1)], 3);
    *rig.source.config.lock().expect("lock") = None;
    let report = rig.tick();
    assert!(report.error.expect("error").contains("missing"));
    *rig.source.config.lock().expect("lock") = Some("{\"version\": 1, \"nope\": true}".to_string());
    let report = rig.tick();
    assert!(report.error.expect("error").contains("broken"));
    assert_eq!(rig.host.with(|s| s.calls), 0);
}

#[test]
fn phase_zero_keeps_the_train_off_with_a_plain_reason_and_touches_nothing() {
    let rig = rig("phasezero", vec![pull(1)], 3);
    *rig.source.config.lock().expect("lock") = Some(config_text_at(3, 0));
    let report = rig.tick();
    let error = report.error.expect("error");
    assert!(error.contains("phase 0"), "{error}");
    assert!(report.steps.is_empty());
    assert_eq!(rig.host.with(|s| s.calls), 0);
    assert!(store::all(rig.tmp.path()).expect("all").is_empty());
    *rig.source.config.lock().expect("lock") = Some(config_text_at(3, 1));
    assert!(rig.tick().error.is_none());
}

#[test]
fn a_host_that_is_not_set_up_says_so_and_changes_nothing() {
    use crate::delivery_train::Train;
    use notchling_engine::delivery::train::host::NotSetUp;
    use std::sync::Arc;
    let rig = rig("notsetup", Vec::new(), 3);
    let train = Train::new(
        Arc::new(NotSetUp),
        rig.source.clone(),
        rig.tmp.path().to_path_buf(),
        Arc::new(Vec::new),
        Arc::new(|| 1),
    );
    let report = train.tick(&rig.repo());
    assert!(report.error.expect("error").contains("no GitHub side"));
    assert!(store::all(rig.tmp.path()).expect("all").is_empty());
}

#[test]
fn a_hold_made_after_the_landing_was_chosen_still_stops_it() {
    let rig = rig("held-landing", vec![pull(1)], 3);
    rig.tick();
    rig.host.with(|s| s.moved_on = None);
    let mut kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    let _ = kept.advance(
        &notchling_engine::delivery::config::Train::default(),
        notchling_engine::delivery::train::machine::Observation::Checks {
            result: notchling_engine::delivery::train::checks::Checks::Green,
            now: 1,
        },
    );
    assert_eq!(kept.position(), "landing");
    let mut held = kept.clone();
    held.hold_project("stop");
    store::save(rig.tmp.path(), "octo/hello", &kept).expect("save");
    store::modify(rig.tmp.path(), "octo/hello", |_| Ok(held)).expect("hold");
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert!(rig.host.with(|s| s.landed.is_empty()));
    assert_eq!(rig.main(), MAIN);
}

#[test]
fn a_cycle_never_erases_a_hold_made_while_it_ran() {
    let rig = rig("keep-hold", vec![pull(1)], 3);
    rig.tick();
    store::modify(rig.tmp.path(), "octo/hello", |kept| {
        let mut state = kept.expect("kept");
        state.hold_project("stop");
        Ok(state)
    })
    .expect("hold");
    rig.tick();
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    assert!(kept.holds.project.is_some());
}

#[test]
fn a_second_attempt_that_passes_after_a_lost_save_is_a_flake_and_never_lands() {
    let rig = rig("lost-save", vec![pull(1)], 3);
    rig.tick();
    rig.host.with(|s| {
        s.attempts.insert("cand1".to_string(), 2);
    });
    rig.tick();
    assert!(rig
        .host
        .with(|s| s.landed.iter().all(|(_, sha)| sha != "cand1")));
}

#[test]
fn a_broken_kept_state_stops_the_cycle_and_is_left_alone() {
    let rig = rig("broken-kept", vec![pull(1)], 3);
    notchling_engine::store::put_doc(rig.tmp.path(), store::DOC, "{nope").expect("put");
    let report = rig.tick();
    assert!(report.error.expect("error").contains("can't be read"));
    assert_eq!(rig.host.with(|s| s.calls), 0);
}

#[test]
fn a_rerun_with_nothing_to_rerun_sends_the_pull_back_and_saves_the_state() {
    let rig = rig("norerun", vec![pull(1)], 3);
    rig.host.with(|s| {
        s.culprits.insert(1);
        s.nothing_to_rerun = true;
    });
    rig.tick();
    let report = rig.tick();
    assert_eq!(report.error, None);
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1, "{report:?}");
    assert_eq!(ejected[0].number, 1);
    assert!(rig.host.with(|s| s.reruns.is_empty()));
    let kept = store::load(rig.tmp.path(), "octo/hello")
        .expect("load")
        .expect("state");
    assert!(matches!(kept.phase, Phase::Idle), "{:?}", kept.phase);
    assert!(kept.ejected.contains_key(&1));
    let again = rig.tick();
    assert_eq!(again.error, None);
    assert_eq!(rig.host.with(|s| s.ejected.len()), 1);
    assert_eq!(rig.main(), MAIN);
}

#[test]
fn a_batch_with_nothing_to_rerun_is_searched_for_the_breaking_pull() {
    let rig = rig("norerun-batch", (1..=3).map(pull).collect(), 3);
    rig.host.with(|s| {
        s.culprits.insert(2);
        s.nothing_to_rerun = true;
    });
    let rounds = rig.settle(40);
    assert!(rounds < 40);
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 2);
    assert!(rig.host.with(|s| s.reruns.is_empty()));
    let mut landed: Vec<u64> = rig.host.with(|s| {
        s.landed
            .iter()
            .flat_map(|(_, sha)| s.built[sha].clone())
            .collect()
    });
    landed.sort();
    assert_eq!(landed, vec![1, 3]);
}

#[test]
fn a_rerun_that_failed_before_a_lost_save_sends_the_pull_back_without_a_third_run() {
    let rig = rig("lost-save-failed", vec![pull(1)], 3);
    rig.host.with(|s| {
        s.culprits.insert(1);
    });
    rig.tick();
    rig.host.with(|s| {
        s.attempts.insert("cand1".to_string(), 2);
    });
    let report = rig.tick();
    assert_eq!(report.error, None);
    assert!(rig.host.with(|s| s.reruns.is_empty()), "{report:?}");
    let ejected = rig.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 1);
    assert!(rig.host.with(|s| s.quarantined.is_empty()));
    assert_eq!(rig.main(), MAIN);
}
