use super::{landed, Case, REPO};
use crate::delivery_train::rig_tests::{allow_landing, pull};
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::shadow::End;
use notchling_work::delivery::train::store;

const SETTLED: u64 = 91 * 60;

impl Case {
    fn lands_next(&self, number: u64) -> String {
        self.rig.host.with(|s| s.ready.push(pull(number)));
        self.cycles(3);
        self.rig.main()
    }

    fn record_of(&self, sha: &str) -> Revert {
        revert::ready(self.rig.tmp.path(), REPO)
            .expect("ready")
            .into_iter()
            .find(|r| r.sha == sha)
            .expect("record")
    }

    fn cancel(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.red.remove(sha);
            s.cancelled.insert(sha.to_string());
        });
    }

    fn main_moves_to(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.landed.push((s.main.clone(), sha.to_string()));
            s.main = sha.to_string();
        });
    }
}

#[test]
fn a_landing_on_top_of_one_whose_checks_were_cancelled_is_still_judged() {
    let case = landed("revert-base-cancelled");
    case.cancel("cand1");
    assert_eq!(case.lands_next(2), "cand2");
    case.redden("cand2");
    case.cycles(8);
    assert_eq!(
        case.record_of("cand2").seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
    assert_eq!(case.drops(), 1);
    assert_eq!(case.hold(), None);
}

#[test]
fn a_second_run_the_next_landing_cancelled_is_judged_by_what_main_says_now() {
    let case = landed("revert-rerun-cancelled");
    case.redden("cand1");
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Rerun);
    case.cancel("cand1");
    case.main_moves_to("other");
    case.cycles(3);
    case.nothing_taken_back();

    case.redden("other");
    case.cycles(8);
    assert_eq!(
        case.record().seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
    assert_eq!(case.drops(), 1);
}

#[test]
fn a_landing_main_no_longer_has_is_not_blamed_for_what_fails_there() {
    let case = landed("revert-rerun-replaced");
    case.redden("cand1");
    case.cycles(1);
    case.cancel("cand1");
    case.rig.host.with(|s| {
        s.landed.retain(|(_, to)| to != "cand1");
        s.main = "replaced".into();
    });
    case.redden("replaced");
    case.cycles(4);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_second_run_that_was_cancelled_while_main_passes_is_let_go() {
    let case = landed("revert-rerun-gone");
    case.redden("cand1");
    case.cycles(1);
    case.cancel("cand1");
    case.main_moves_to("other");
    case.wait(SETTLED);
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_second_run_that_never_ends_is_handed_to_a_person() {
    let case = landed("revert-rerun-lost");
    case.redden("cand1");
    case.cycles(1);
    case.cancel("cand1");
    case.cycles(3);
    case.nothing_taken_back();
    case.wait(SETTLED);
    case.cycles(5);
    assert_eq!(case.pulls(), 0);
    assert!(case.hold().is_some());
    assert_eq!(
        case.said("held main failed rust-test"),
        1,
        "{:?}",
        case.told.lines()
    );
}

#[test]
fn a_landing_whose_checks_were_cancelled_is_not_asked_about_for_two_days() {
    let case = landed("revert-cancelled");
    case.cancel("cand1");
    case.cycles(3);
    assert_eq!(case.record().seen, Seen::Watching);
    case.wait(SETTLED);
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_landing_that_failed_only_by_the_one_under_it_costs_nothing_once_that_is_gone() {
    let case = landed("revert-innocent");
    assert_eq!(case.lands_next(2), "cand2");
    case.redden("cand1");
    case.redden("cand2");
    case.cycles(8);
    assert_eq!(case.record_of("cand1").seen, Seen::Reverted);
    assert_eq!(case.drops(), 1);
    case.cancel("cand1");
    allow_landing(&case.rig.train, case.rig.tmp.path());
    case.cycles(5);
    case.wait(SETTLED);
    case.cycles(2);
    assert_eq!(case.record_of("cand2").seen, Seen::Left);
    assert_eq!(case.drops(), 1, "{:?}", case.told.lines());
    assert_eq!(case.hold(), None);
    assert_eq!(case.pulls(), 1);
}

#[test]
fn a_check_that_cannot_run_again_is_handed_to_a_person() {
    let case = landed("revert-norerun");
    case.rig.host.with(|s| s.nothing_to_rerun = true);
    case.redden("cand1");
    case.cycles(6);
    assert_eq!(case.pulls(), 0);
    assert_eq!(case.drops(), 1);
    assert!(case.hold().is_some());
    assert_eq!(case.said("held main failed rust-test"), 1);
    assert!(case
        .told
        .lines()
        .iter()
        .any(|l| l.contains("can't be run again")));
}

#[test]
fn a_landing_a_person_has_to_look_at_does_not_hide_a_newer_broken_one() {
    let case = landed("revert-blocked-then-new");
    case.rig.host.with(|s| s.nothing_to_rerun = true);
    case.redden("cand1");
    case.cycles(3);
    assert!(case.hold().is_some());

    case.rig.host.with(|s| {
        s.nothing_to_rerun = false;
        s.red.clear();
    });
    store::modify(case.rig.tmp.path(), REPO, |kept| {
        let mut state = kept.expect("kept");
        state.resume_project();
        Ok(state)
    })
    .expect("resume");
    allow_landing(&case.rig.train, case.rig.tmp.path());
    assert_eq!(case.lands_next(2), "cand2");
    case.redden("cand2");
    case.cycles(8);
    assert_eq!(
        case.record_of("cand2").seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
}

#[test]
fn a_revert_a_person_merged_ends_the_hold_too() {
    let case = landed("revert-by-hand");
    case.redden("cand1");
    case.rig.host.with(|s| {
        s.running.insert("cand2".into());
    });
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    assert!(case.hold().is_some());
    case.main_moves_to("by-hand");
    case.rig.host.with(|s| {
        s.ends.insert(900, End::Merged);
        s.ready.clear();
    });
    case.cycles(2);
    assert_eq!(case.record().seen, Seen::Reverted);
    assert_eq!(case.hold(), None);
    assert_eq!(case.said("reverted 900 [1]"), 1, "{:?}", case.told.lines());
}

#[test]
fn a_switch_that_is_off_is_told_once_and_the_revert_goes_on_when_it_is_on_again() {
    for step in ["commit", "branch", "pull"] {
        let case = landed(&format!("revert-off-{step}"));
        case.redden("cand1");
        case.rig.host.with(|s| {
            s.refused.insert(step);
        });
        case.cycles(6);
        assert_eq!(case.pulls(), 0, "{step}");
        let told: Vec<String> = case
            .told
            .lines()
            .into_iter()
            .filter(|l| l.contains("switch is off"))
            .collect();
        assert_eq!(told.len(), 1, "{step}: {:?}", case.told.lines());

        case.rig.host.with(|s| s.refused.clear());
        case.cycles(8);
        assert_eq!(case.landings(), 2, "{step}: {:?}", case.told.lines());
        assert_eq!(case.hold(), None, "{step}");
    }
}

#[test]
fn a_landing_that_passes_costs_no_more_than_its_checks() {
    let case = landed("revert-cheap");
    case.rig.host.with(|s| {
        s.down.insert("on_main");
    });
    let report = case.rig.tick();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    case.wait(SETTLED);
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Green);
}
