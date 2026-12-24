use super::{case_of, landed, Case, REPO};
use crate::delivery_cli::delivery_text;
use crate::delivery_train::ops::DeliveryTrainOps;
use crate::delivery_train::rig_tests::{allow_landing, pull};
use crate::delivery_train::WAITS_FOR_MAIN;
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::shadow::End;
use notchling_work::delivery::train::machine::Phase;
use notchling_work::delivery::train::store;
use serde_json::{json, Value};

const TIMEOUT: u64 = 90 * 60;
const HOUR: u64 = 3600;

impl Case {
    fn asks_for(&self, number: u64) {
        self.rig.host.with(|s| s.ready.push(pull(number)));
    }

    fn lands_next(&self, number: u64) -> String {
        self.asks_for(number);
        let before = self.rig.main();
        for _ in 0..3 {
            self.cycles(1);
            if self.rig.main() != before {
                break;
            }
        }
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
        self.settle(sha);
        self.rig.host.with(|s| {
            s.cancelled.insert(sha.to_string());
        });
    }

    fn main_moves_to(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.landed.push((s.main.clone(), sha.to_string()));
            s.main = sha.to_string();
        });
    }

    fn a_person_resumes(&self) {
        store::modify(self.rig.tmp.path(), REPO, |kept| {
            let mut state = kept.expect("kept");
            state.resume_project();
            Ok(state)
        })
        .expect("resume");
        allow_landing(&self.rig.train, self.rig.tmp.path());
    }

    fn told_of(&self, text: &str) -> usize {
        let told = self.told.lines();
        told.iter().filter(|line| line.contains(text)).count()
    }
}

fn status(case: &Case) -> (Value, String) {
    let group = DeliveryTrainOps::new(case.rig.train.clone());
    let reply = group.status(&json!({"project": REPO})).expect("status");
    let text = delivery_text::train_status(&reply);
    (reply["projects"][0].clone(), text)
}

#[test]
fn the_status_says_what_becomes_of_a_landing() {
    let case = landed("revert-status");
    case.hang("cand1");
    case.asks_for(2);
    case.cycles(3);
    let (row, text) = status(&case);
    assert_eq!(row["landings"][0]["state"], "watching");
    assert_eq!(row["landings"][0]["pulls"], json!([1]));
    assert!(row["run"]["waitsSince"].as_u64().is_some(), "{row}");
    assert!(text.contains("watching main after #1"), "{text}");
    assert!(text.contains("waits for the checks of the last"), "{text}");

    case.settle("cand1");
    case.redden("cand1");
    case.hang("cand3");
    case.cycles(1);
    let (row, text) = status(&case);
    assert_eq!(row["landings"][0]["state"], "rerun");
    assert_eq!(row["landings"][0]["failed"], json!(["rust-test"]));
    assert!(
        text.contains("failed rust-test after #1: it runs"),
        "{text}"
    );

    case.cycles(2);
    let (row, text) = status(&case);
    assert_eq!(row["landings"][0]["state"], "broken");
    assert_eq!(row["landings"][0]["revert"], 900);
    assert!(text.contains("after #1: #900 takes it back"), "{text}");

    case.settle("cand3");
    case.cycles(2);
    let (row, text) = status(&case);
    assert_eq!(row["landings"][0]["pulls"], json!([900]), "newest first");
    assert_eq!(row["landings"][1]["state"], "reverted", "{row}");
    assert!(text.contains("after #1: #900 took it back"), "{text}");
}

#[test]
fn the_status_lists_no_landing_that_nothing_watches() {
    let case = case_of("revert-status-off", 3, false, Some(Vec::new()));
    case.first_lands();
    assert_eq!(status(&case).0["landings"], json!([]));
}

#[test]
fn the_next_landing_waits_until_main_passes() {
    let case = landed("revert-next-waits");
    case.hang("cand1");
    case.asks_for(2);
    case.cycles(5);
    assert_eq!(case.rig.main(), "cand1");
    let report = case.rig.tick();
    assert!(
        report.notes.contains(&WAITS_FOR_MAIN.to_string()),
        "{:?}",
        report.notes
    );
    case.settle("cand1");
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand2");
    assert_eq!(case.record_of("cand1").seen, Seen::Green);
}

#[test]
fn the_next_landing_waits_while_a_failed_check_runs_again() {
    let case = landed("revert-next-waits-rerun");
    case.redden("cand1");
    case.asks_for(2);
    case.cycles(1);
    case.hang("cand1");
    case.cycles(2);
    case.wait(TIMEOUT + HOUR);
    case.cycles(2);
    assert_eq!(case.rig.main(), "cand1");
    case.settle("cand1");
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand2");
    case.nothing_taken_back();
}

#[test]
fn main_that_never_answers_holds_the_next_landing_up_for_one_timeout() {
    let case = landed("revert-next-limit");
    case.hang("cand1");
    case.asks_for(2);
    case.cycles(3);
    case.wait(TIMEOUT - 10 * 60);
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand1");
    case.wait(10 * 60);
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand2");
    assert_eq!(case.record_of("cand2").ground.unsure, ["rust-test"]);
}

#[test]
fn a_cancelled_check_runs_again_before_the_next_landing() {
    let case = landed("revert-cancelled-once");
    case.cancel("cand1");
    case.asks_for(2);
    case.cycles(1);
    assert_eq!(case.reruns(), ["cand1"]);
    assert_eq!(case.rig.main(), "cand1");
    case.settle("cand1");
    case.cycles(1);
    assert_eq!(case.record_of("cand1").seen, Seen::Green);
    assert_eq!(case.rig.main(), "cand2");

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
fn a_check_that_is_cancelled_every_time_is_asked_for_five_times() {
    let case = landed("revert-cancelled");
    case.cancel("cand1");
    case.cycles(3);
    assert_eq!(case.record().seen, Seen::Rerun);
    case.cycles(6);
    assert_eq!(case.record().seen, Seen::Left);
    assert_eq!(case.reruns().len(), 5);
    case.nothing_taken_back();
}

#[test]
fn a_landing_on_a_base_without_a_result_is_not_blamed_without_a_person() {
    let case = landed("revert-base-cancelled");
    case.cancel("cand1");
    case.cycles(9);
    assert_eq!(case.record_of("cand1").seen, Seen::Left);
    assert_eq!(case.lands_next(2), "cand2");
    assert_eq!(case.record_of("cand2").ground.unsure, ["rust-test"]);

    case.redden("cand2");
    case.cycles(8);
    assert_eq!(case.pulls(), 0, "{:?}", case.told.lines());
    assert_eq!(case.record_of("cand2").seen, Seen::Broken);
    assert!(case.hold().is_some());
    assert_eq!(case.told_of("failed before the landing"), 1);
}

#[test]
fn a_check_the_base_failed_too_is_not_a_reason_but_another_one_is() {
    let case = landed("revert-base-red");
    case.settle("cand1");
    case.cycles(1);
    case.redden("cand1");
    assert_eq!(case.lands_next(2), "cand2");
    assert_eq!(case.record_of("cand2").ground.failed, ["rust-test"]);

    case.redden("cand2");
    case.rig.host.with(|s| {
        s.red_guard.insert("cand2".into());
    });
    case.cycles(3);
    assert_eq!(case.record_of("cand2").failed, ["guard"]);
    assert_eq!(case.drops(), 1);
}

#[test]
fn a_later_commit_that_fails_is_not_pinned_on_an_earlier_landing() {
    let case = landed("revert-later-red");
    case.cancel("cand1");
    case.main_moves_to("other");
    case.redden("other");
    case.cycles(1);
    assert_eq!(case.reruns(), ["cand1"], "it is asked about itself");
    case.settle("cand1");
    case.cycles(6);
    assert_eq!(case.record().seen, Seen::Green);
    case.nothing_taken_back();
}

#[test]
fn nothing_runs_again_while_mains_newest_commit_is_being_checked() {
    let case = landed("revert-tip-runs");
    case.redden("cand1");
    case.main_moves_to("other");
    case.hang("other");
    case.cycles(5);
    assert!(case.reruns().is_empty(), "it would cancel those checks");
    assert_eq!(case.record().seen, Seen::Rerun);

    case.settle("other");
    case.redden("other");
    case.cycles(1);
    assert_eq!(case.reruns(), ["cand1"]);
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
fn a_second_run_that_was_cancelled_runs_once_more() {
    let case = landed("revert-rerun-cancelled");
    case.redden("cand1");
    case.cycles(1);
    case.cancel("cand1");
    case.main_moves_to("other");
    case.hang("other");
    case.cycles(3);
    assert_eq!(case.record().seen, Seen::Rerun);
    case.nothing_taken_back();

    case.settle("cand1");
    case.redden("cand1");
    case.settle("other");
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
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_second_run_that_never_ends_is_handed_to_a_person_once() {
    for (tag, wait) in [("hours", 7 * HOUR), ("days", 50 * HOUR)] {
        let case = landed(&format!("revert-rerun-lost-{tag}"));
        case.redden("cand1");
        case.cycles(1);
        case.hang("cand1");
        case.wait(5 * HOUR);
        case.cycles(3);
        case.nothing_taken_back();
        case.wait(wait);
        case.cycles(5);
        assert_eq!(case.pulls(), 0, "{tag}");
        assert!(case.hold().is_some() || wait > 48 * HOUR, "{tag}");
        let told = case.told.lines();
        assert_eq!(case.said("held main failed rust-test"), 1, "{told:?}");
        assert_eq!(case.told_of("gave no result"), 1, "{told:?}");
        assert_eq!(case.drops(), 0, "{tag}: it failed only once");
    }
}

#[test]
fn a_landing_that_failed_only_by_the_one_under_it_costs_nothing_once_that_is_gone() {
    let case = landed("revert-innocent");
    case.hang("cand1");
    case.asks_for(2);
    case.cycles(2);
    case.wait(TIMEOUT);
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand2");

    case.settle("cand1");
    case.redden("cand1");
    case.redden("cand2");
    case.cycles(8);
    assert_eq!(case.record_of("cand1").seen, Seen::Reverted);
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
    assert_eq!(case.drops(), 0, "it failed only once");
    assert_eq!(case.mistakes(), 0);
    assert!(case.hold().is_some());
    assert_eq!(case.said("held main failed rust-test"), 1);
    assert_eq!(case.told_of("can't be run again"), 1);
}

#[test]
fn a_landing_whose_second_run_never_ends_on_a_red_base_is_told_once() {
    let case = case_of("revert-red-base-lost", 3, true, Some(Vec::new()));
    case.redden("main0");
    case.first_lands();
    for (number, sha, seen) in [(2, "cand1", Seen::Broken), (3, "cand2", Seen::Left)] {
        case.redden(sha);
        case.cycles(1);
        case.hang(sha);
        case.wait(5 * HOUR);
        case.cycles(1);
        assert_eq!(case.said("held"), usize::from(sha != "cand1"), "{sha}");
        case.wait(2 * HOUR);
        case.cycles(4);
        assert_eq!(case.record_of(sha).seen, seen, "{sha}");
        let told = case.told.lines();
        assert_eq!(case.told_of("failed before the landing too"), 1, "{told:?}");
        assert_eq!(case.drops(), 0);
        if sha == "cand1" {
            assert!(case.hold().is_some());
            case.settle(sha);
            case.redden(sha);
            case.a_person_resumes();
            assert_eq!(case.lands_next(number), "cand2");
        }
    }
    assert_eq!(case.hold(), None);
}

#[test]
fn a_landing_on_a_revert_that_did_not_help_is_told_to_a_person() {
    let case = landed("revert-no-help");
    case.redden("cand1");
    case.cycles(9);
    assert_eq!(case.record_of("cand1").seen, Seen::Reverted);
    assert_eq!(case.record_of("cand2").prs, [900]);
    case.redden("cand2");
    case.a_person_resumes();
    assert_eq!(case.lands_next(2), "cand3");
    assert_eq!(case.record_of("cand3").ground.failed, ["rust-test"]);
    case.redden("cand3");
    case.cycles(5);
    let told = case.told.lines();
    assert_eq!(case.record_of("cand3").seen, Seen::Broken, "{told:?}");
    assert_eq!(case.told_of("failed before the landing too"), 1, "{told:?}");
    assert!(case.hold().is_some());
}

#[test]
fn a_hold_that_starts_after_a_person_resumed_is_told() {
    let case = landed("revert-late-hold");
    case.hang("cand1");
    case.asks_for(2);
    case.cycles(2);
    case.wait(TIMEOUT);
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand2");

    case.rig.host.with(|s| s.nothing_to_rerun = true);
    case.settle("cand1");
    case.redden("cand1");
    case.redden("cand2");
    case.cycles(1);
    let first = case.hold().expect("the first landing holds");
    assert!(first.contains("#1 landed"), "{first}");
    case.rig.host.with(|s| {
        s.nothing_to_rerun = false;
        s.red_guard.insert("cand2".into());
    });
    case.cycles(4);
    let newer = "main failed guard after #2 landed";
    assert_eq!(case.said(&format!("broken {newer}")), 1);
    assert_eq!(case.hold(), Some(first));

    case.a_person_resumes();
    case.cycles(1);
    assert_eq!(case.hold().as_deref(), Some(newer));
    assert_eq!(case.said(&format!("held {newer}")), 1);
    case.cycles(6);
    assert_eq!(
        case.record_of("cand2").seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
    assert_eq!(case.hold(), None);
    assert_eq!(case.said(&format!("held {newer}")), 1);
}

#[test]
fn a_revert_that_is_still_open_after_two_days_lands_only_when_a_person_approves_it() {
    let case = landed("revert-two-days");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.wait(49 * HOUR);
    case.rig.host.with(|s| {
        s.running.clear();
        for pull in &mut s.ready {
            pull.approved_at_head = true;
        }
    });
    case.cycles(8);
    let told = case.told.lines();
    assert_eq!(case.rig.main(), "cand1", "{told:?}");
    assert_eq!(case.told_of("needs a person's approval"), 1, "{told:?}");
    assert!(case.hold().is_some());

    case.rig
        .host
        .with(|s| s.persons = Some([900].into_iter().collect()));
    case.cycles(6);
    assert_eq!(
        case.record_of("cand1").seen,
        Seen::Reverted,
        "{:?}",
        case.told.lines()
    );
    assert_eq!(case.hold(), None);
}

#[test]
fn a_landing_on_one_a_person_was_told_about_does_not_tell_them_again() {
    let case = case_of("revert-chain", 3, true, Some(Vec::new()));
    case.redden("main0");
    case.first_lands();
    case.redden("cand1");
    case.cycles(5);
    assert_eq!(case.said("held"), 1, "{:?}", case.told.lines());
    case.a_person_resumes();
    for (number, sha) in [(2, "cand2"), (3, "cand3")] {
        assert_eq!(case.lands_next(number), sha);
        assert_eq!(case.record_of(sha).ground.failed, ["rust-test"]);
        case.redden(sha);
        case.cycles(5);
        assert_eq!(case.record_of(sha).seen, Seen::Left, "{sha}");
        assert_eq!(case.hold(), None, "{sha}");
    }
    assert_eq!(case.said("held"), 1, "{:?}", case.told.lines());
}

#[test]
fn a_commit_without_a_result_on_top_stops_the_revert_until_main_fails_again() {
    for skipped in [true, false] {
        let case = landed(&format!("revert-silent-tip-{skipped}"));
        case.redden("cand1");
        case.hang("cand2");
        case.cycles(4);
        assert_eq!(case.pulls(), 1);
        case.settle("cand2");
        if skipped {
            case.rig.host.with(|s| {
                s.silent.insert("by-hand".into());
            });
        } else {
            case.cancel("by-hand");
        }
        case.main_moves_to("by-hand");
        for _ in 0..4 {
            case.wait(10 * 60);
            case.cycles(1);
        }
        let told = case.told.lines();
        assert_eq!(case.rig.main(), "by-hand", "{told:?}");
        assert!(case.record().work.blocked.is_none(), "{told:?}");
        assert_eq!(case.told_of("has no result for these checks"), 1);
        assert_eq!(case.told_of("close the revert #900"), 1, "{told:?}");

        case.settle("by-hand");
        case.rig.host.with(|s| s.silent.clear());
        case.redden("by-hand");
        case.cycles(10);
        assert_eq!(
            case.record().seen,
            Seen::Reverted,
            "{:?}",
            case.told.lines()
        );
        assert_eq!(case.hold(), None);
    }
}

#[test]
fn a_revert_that_is_not_needed_any_more_lands_only_when_a_person_approves_it() {
    let case = landed("revert-leftover");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.main_moves_to("repaired");
    case.settle("cand2");
    case.cycles(3);
    assert_eq!(case.told_of("close the revert #900"), 1);

    case.a_person_resumes();
    case.rig.host.with(|s| {
        for pull in &mut s.ready {
            pull.approved_at_head = true;
            pull.gate_ok = true;
        }
    });
    case.cycles(8);
    assert_eq!(case.rig.main(), "repaired", "{:?}", case.told.lines());

    case.rig
        .host
        .with(|s| s.persons = Some([900].into_iter().collect()));
    case.cycles(4);
    assert_ne!(case.rig.main(), "repaired", "a person wants it");
}

#[test]
fn a_revert_given_up_while_it_was_tested_does_not_land() {
    let case = landed("revert-given-up");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.a_person_resumes();
    case.settle("cand1");
    case.rig.host.with(|s| {
        s.rounds.insert("cand1".into(), 3);
        for pull in &mut s.ready {
            pull.approved_at_head = true;
        }
    });
    case.settle("cand2");
    case.cycles(4);
    assert_eq!(case.told_of("close the revert #900"), 1);
    assert_eq!(case.rig.main(), "cand1", "{:?}", case.told.lines());
}

#[test]
fn a_revert_that_may_not_land_yet_lets_the_train_go_on_after_one_timeout() {
    let case = landed("revert-last-step");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.a_person_resumes();
    case.hang("cand1");
    case.settle("cand2");
    case.cycles(3);
    let landing = |case: &Case| matches!(case.phase(), Some(Phase::Landing(_)));
    assert!(landing(&case), "{:?}", case.phase());
    assert_eq!(case.rig.main(), "cand1");
    case.wait(TIMEOUT);
    case.cycles(1);
    assert!(!landing(&case), "{:?}", case.phase());
    assert_eq!(case.rig.main(), "cand1");
}

#[test]
fn a_base_whose_checks_have_not_started_is_waited_for() {
    let case = case_of("revert-base-new", 3, true, Some(Vec::new()));
    case.rig.host.with(|s| {
        s.silent.insert("main0".into());
    });
    case.cycles(4);
    assert_eq!(case.rig.main(), "main0");
    case.rig.host.with(|s| s.silent.clear());
    case.redden("main0");
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand1");
    assert_eq!(case.record().ground.failed, ["rust-test"]);
}

#[test]
fn a_base_without_checks_holds_the_landing_up_for_ten_minutes() {
    let case = case_of("revert-base-none", 3, true, Some(Vec::new()));
    case.rig.host.with(|s| {
        s.silent.insert("main0".into());
    });
    case.cycles(3);
    assert_eq!(case.rig.main(), "main0");
    case.wait(10 * 60);
    case.cycles(1);
    assert_eq!(case.rig.main(), "cand1");
    assert_eq!(case.record().ground.unsure, ["guard", "rust-test"]);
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
    case.a_person_resumes();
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
fn a_revert_that_waits_for_a_person_does_not_hide_a_newer_broken_landing() {
    let case = landed("revert-open-then-new");
    case.rig
        .host
        .with(|s| s.revert_paths = vec!["Cargo.lock".into()]);
    case.redden("cand1");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    assert!(case.record_of("cand1").work.blocked.is_none());

    case.a_person_resumes();
    assert_eq!(case.lands_next(2), "cand2");
    case.redden("cand2");
    case.rig.host.with(|s| {
        s.red_guard.insert("cand2".into());
    });
    case.cycles(4);
    assert_eq!(case.record_of("cand1").seen, Seen::Broken);
    assert_eq!(case.record_of("cand2").seen, Seen::Broken);
    assert_eq!(case.said("broken main failed guard after #2 landed"), 1);
    assert_eq!(case.pulls(), 2, "{:?}", case.told.lines());
    assert!(case.hold().is_some());
}

#[test]
fn a_revert_whose_checks_never_finish_is_told_at_once_and_given_up_after_three() {
    let case = landed("revert-times-out");
    case.redden("cand1");
    for sha in ["cand2", "cand3", "cand4", "cand5"] {
        case.hang(sha);
    }
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.wait(TIMEOUT);
    case.cycles(2);
    assert_eq!(case.told_of("didn't finish in time"), 1);
    assert!(case.record().work.blocked.is_none());
    for _ in 0..3 {
        case.wait(TIMEOUT);
        case.cycles(2);
    }
    let told = case.told.lines();
    assert!(case.record().work.blocked.is_some(), "{told:?}");
    assert_eq!(case.told_of("didn't finish in time 3 times"), 1, "{told:?}");
    let built = case.rig.host.with(|s| s.built.len());
    case.wait(TIMEOUT);
    case.cycles(4);
    assert_eq!(case.rig.host.with(|s| s.built.len()), built);
    assert_eq!(case.told.lines(), told);
    assert!(case.hold().is_some());
}

#[test]
fn a_revert_a_person_merged_ends_the_hold_too() {
    let case = landed("revert-by-hand");
    case.redden("cand1");
    case.hang("cand2");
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
        let told = case.told.lines();
        assert_eq!(case.told_of("switch is off"), 1, "{step}: {told:?}");

        case.rig.host.with(|s| s.refused.clear());
        case.cycles(8);
        assert_eq!(case.landings(), 2, "{step}: {:?}", case.told.lines());
        assert_eq!(case.hold(), None, "{step}");
    }
}

#[test]
fn a_required_check_that_does_not_run_on_main_is_not_waited_for_all_day() {
    let case = landed("revert-silent");
    case.rig.host.with(|s| {
        s.silent.insert("cand1".into());
    });
    case.cycles(5);
    assert_eq!(case.record().seen, Seen::Watching);
    case.wait(10 * 60);
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_landing_that_passes_costs_no_more_than_its_checks() {
    let case = landed("revert-cheap");
    case.rig.host.with(|s| {
        s.down.insert("on_main");
    });
    let report = case.rig.tick();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    assert_eq!(case.record().seen, Seen::Green);
}
