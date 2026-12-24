use super::{case_of, landed, Case, REPO};
use crate::delivery_train::rig_tests::pull;
use notchling_work::delivery::autonomy::{self, Level};
use notchling_work::delivery::revert::{self, Seen};
use notchling_work::delivery::train::landed::Ground;
use notchling_work::delivery::train::machine::{Landing, Phase};
use notchling_work::delivery::train::store;

#[test]
fn a_restart_after_every_cycle_opens_one_pull_request_and_drops_one_level() {
    let mut case = landed("revert-restart");
    case.redden("cand1");
    for _ in 0..14 {
        case.cycles(1);
        case.restart();
    }
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.drops(), 1);
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    assert_eq!(case.hold(), None);
    assert_eq!(case.said("broken"), 1);
    assert_eq!(case.said("reverted"), 1);
}

#[test]
fn github_away_at_any_step_goes_on_where_it_stopped() {
    for step in [
        "on_main", "checks", "rerun", "tip", "commit", "branch", "pull",
    ] {
        let mut case = landed(&format!("revert-away-{step}"));
        case.redden("cand1");
        if step == "on_main" {
            case.redden("other");
            case.rig.host.with(|s| s.main = "other".into());
        }
        case.rig.host.with(|s| {
            s.down.insert(step);
        });
        case.cycles(4);
        case.restart();
        assert_eq!(case.pulls(), 0, "{step}");
        case.rig.host.with(|s| {
            s.down.clear();
        });
        case.cycles(10);
        assert_eq!(case.pulls(), 1, "{step}");
        assert_eq!(case.drops(), 1, "{step}");
        assert_eq!(case.landings(), 2, "{step}: {:?}", case.told.lines());
        assert_eq!(case.hold(), None, "{step}");
        assert_eq!(case.said("broken"), 1, "{step}");
    }
}

#[test]
fn progress_lost_between_two_writes_opens_no_second_pull_request_or_drop() {
    let case = landed("revert-lost");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    revert::change(case.rig.tmp.path(), REPO, "cand1", |r| {
        r.work.number = None;
        r.work.head = None;
        r.work.dropped = false;
        r.work.held = false;
    })
    .expect("change");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.drops(), 1);
    assert_eq!(case.record().work.number, Some(900));
}

#[test]
fn two_daemons_open_one_pull_request_and_drop_one_level() {
    let mut case = landed("revert-two");
    let first = case.rig.train.clone();
    case.restart();
    let second = case.rig.train.clone();
    case.redden("cand1");
    for turn in 0..14 {
        case.rig.train = if turn % 2 == 0 {
            first.clone()
        } else {
            second.clone()
        };
        case.cycles(1);
    }
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.drops(), 1);
    assert_eq!(case.landings(), 2);
}

#[test]
fn a_restart_after_main_moved_to_the_revert_still_ends_the_hold() {
    let mut case = landed("revert-crash");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    let Some(Phase::Testing(run)) = case.phase() else {
        panic!("the revert is being tested: {:?}", case.phase());
    };
    case.rig.host.with(|s| {
        s.running.clear();
        s.main = run.candidate.clone();
        s.landed.push((run.base.clone(), run.candidate.clone()));
        s.ready.clear();
    });
    store::modify(case.rig.tmp.path(), REPO, |kept| {
        let mut state = kept.expect("kept");
        state.phase = Phase::Landing(Landing {
            base: run.base.clone(),
            sha: run.candidate.clone(),
            members: run.members.clone(),
            then: Vec::new(),
            bisected: false,
            waited: 0,
            ground: Some(Ground::default()),
        });
        Ok(state)
    })
    .expect("modify");
    case.restart();
    case.cycles(3);
    assert_eq!(case.record().seen, Seen::Reverted);
    assert_eq!(case.hold(), None);
    assert_eq!(case.said("reverted"), 1);
}

#[test]
fn a_landing_saved_just_before_main_moved_is_watched_after_a_restart() {
    let case = stopped_while_landing("revert-crash-landing", false);
    case.cycles(1);
    assert_eq!(case.record().ground.mark, 2);
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(
        case.record().seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
}

#[test]
fn a_landing_somebody_built_on_before_the_restart_is_not_forgotten() {
    let case = stopped_while_landing("revert-crash-moved", true);
    case.cycles(1);
    assert_eq!(case.record().sha, "cand1");
    assert_eq!(case.said("landed [1]"), 1);
    case.redden("cand1");
    case.redden("on-top");
    case.cycles(9);
    assert_eq!(
        case.record().seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
}

fn stopped_while_landing(tag: &str, moved: bool) -> Case {
    let mut case = case_of(tag, 3, true, Some(Vec::new()));
    case.hang("cand1");
    case.cycles(1);
    let Some(Phase::Testing(run)) = case.phase() else {
        panic!("it is being tested: {:?}", case.phase());
    };
    case.settle("cand1");
    case.rig.host.with(|s| {
        s.main = match moved {
            true => "on-top".to_string(),
            false => run.candidate.clone(),
        };
        s.landed.push((run.base.clone(), run.candidate.clone()));
        s.ready.clear();
    });
    store::modify(case.rig.tmp.path(), REPO, |kept| {
        let mut state = kept.expect("kept");
        state.phase = Phase::Landing(Landing {
            base: run.base.clone(),
            sha: run.candidate.clone(),
            members: run.members.clone(),
            then: Vec::new(),
            bisected: false,
            waited: 0,
            ground: Some(Ground {
                mark: 2,
                ..Ground::default()
            }),
        });
        Ok(state)
    })
    .expect("modify");
    case.restart();
    case
}

#[test]
fn a_landing_github_gives_no_answer_about_is_looked_up_again() {
    let case = stopped_while_landing("revert-landed-blip", true);
    let landing = |case: &Case| matches!(case.phase(), Some(Phase::Landing(_)));
    case.rig.host.with(|s| {
        s.down.insert("on_main");
    });
    case.cycles(2);
    assert!(landing(&case), "{:?}", case.phase());
    case.rig.host.with(|s| s.down.clear());
    case.cycles(1);
    assert_eq!(case.said("landed [1]"), 1, "{:?}", case.told.lines());
    assert!(!landing(&case), "{:?}", case.phase());
}

#[test]
fn a_landing_github_does_not_know_any_more_is_given_up() {
    let case = stopped_while_landing("revert-landed-gone", true);
    case.rig.host.with(|s| {
        s.gone.insert("on_main");
    });
    case.cycles(1);
    assert_eq!(case.phase(), Some(Phase::Idle));
    assert_eq!(case.said("landed [1]"), 0);
}

#[test]
fn a_look_at_main_that_fails_while_the_revert_lands_does_not_send_it_back() {
    let case = landed("revert-blip");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    case.rig.host.with(|s| {
        s.running.clear();
        s.down.insert("on_main");
        s.down.insert("pull_end");
    });
    case.cycles(3);
    assert!(
        case.record().work.blocked.is_none(),
        "{:?}",
        case.told.lines()
    );
    case.rig.host.with(|s| s.down.clear());
    case.cycles(6);
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    assert!(case.rig.host.with(|s| s.ejected.is_empty()));
}

#[test]
fn a_revert_github_never_let_it_open_is_handed_to_a_person_after_48_hours() {
    let case = landed("revert-long-away");
    case.redden("cand1");
    case.rig.host.with(|s| {
        s.down.insert("commit");
    });
    case.cycles(3);
    case.wait(49 * 3600);
    case.rig.host.with(|s| s.down.clear());
    case.cycles(3);
    assert_eq!(case.pulls(), 0);
    assert!(case.hold().is_some());
    assert!(case.told.lines().iter().any(|l| l.contains("48 hours")));
}

#[test]
fn an_old_revert_nobody_approved_does_not_hide_a_newer_broken_landing() {
    let case = landed("revert-newer");
    case.rig
        .host
        .with(|s| s.revert_paths = vec!["Cargo.lock".into()]);
    case.redden("cand1");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.wait(72 * 3600);
    store::modify(case.rig.tmp.path(), REPO, |kept| {
        let mut state = kept.expect("kept");
        state.resume_project();
        Ok(state)
    })
    .expect("resume");
    autonomy::set_local(case.rig.tmp.path(), REPO, Level::Tiered, None, "app", 2).expect("level");
    case.settle("cand1");
    case.rig.host.with(|s| s.ready.push(pull(2)));
    case.cycles(2);
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    let second = case.rig.main();
    case.redden(&second);
    case.cycles(6);
    assert_eq!(case.pulls(), 2, "{:?}", case.told.lines());
    assert!(case.hold().is_some());
}
