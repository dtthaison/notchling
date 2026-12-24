use super::rig_tests::{allow_landing, config_text_at, pull, rig, Rig};
use super::{Notices, Train};
use notchling_work::checks::ledger::Ledger;
use notchling_work::delivery::autonomy::{self, Level};
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::train::machine::Phase;
use notchling_work::delivery::train::store;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const REPO: &str = "octo/hello";

#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl Notices for Told {
    fn landed(&self, _: &str, prs: &[u64], _: &str) {
        self.note(format!("landed {prs:?}"));
    }

    fn ejected(&self, _: &str, pr: u64, _: &str) {
        self.note(format!("ejected {pr}"));
    }

    fn held(&self, _: &str, reason: &str) {
        self.note(format!("held {reason}"));
    }

    fn broken(&self, _: &str, reason: &str, lowered: bool) {
        self.note(format!("broken {reason}, lowered {lowered}"));
    }

    fn reverted(&self, _: &str, pr: u64, prs: &[u64], _: &str) {
        self.note(format!("reverted {pr} {prs:?}"));
    }
}

impl Told {
    fn note(&self, line: String) {
        self.0.lock().expect("lock").push(line);
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().expect("lock").clone()
    }
}

fn config(phase: u8, app: bool) -> String {
    let mut config: serde_json::Value =
        serde_json::from_str(&config_text_at(1, phase)).expect("config");
    if app {
        config["deliveryAppId"] = "12345".into();
        config["deliveryAppKey"] = "delivery-app-key".into();
    }
    config.to_string()
}

struct Case {
    rig: Rig,
    told: Arc<Told>,
}

fn case_of(tag: &str, phase: u8, app: bool, persons: Option<Vec<u64>>) -> Case {
    let rig = rig(tag, vec![pull(1)], 1);
    *rig.source.config.lock().expect("lock") = Some(config(phase, app));
    rig.host
        .with(|s| s.persons = persons.map(|all| all.into_iter().collect()));
    allow_landing(&rig.train, rig.tmp.path());
    let told = Arc::new(Told::default());
    rig.train.set_notices(told.clone());
    Case { rig, told }
}

fn landed_with(tag: &str, persons: Option<Vec<u64>>) -> Case {
    let case = case_of(tag, 3, true, persons);
    case.first_lands();
    case
}

fn landed(tag: &str) -> Case {
    landed_with(tag, Some(Vec::new()))
}

impl Case {
    fn first_lands(&self) {
        self.cycles(2);
        assert_eq!(self.rig.main(), "cand1");
    }

    fn cycles(&self, count: usize) {
        for _ in 0..count {
            self.rig.tick();
            self.rig.clock.fetch_add(60, Ordering::SeqCst);
        }
    }

    fn wait(&self, seconds: u64) {
        self.rig.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    fn restart(&mut self) {
        let ticking = self.rig.clock.clone();
        let train = Train::new(
            self.rig.host.clone(),
            self.rig.source.clone(),
            self.rig.tmp.path().to_path_buf(),
            Arc::new(|| vec![("hello-app".to_string(), REPO.to_string())]),
            Arc::new(move || ticking.load(Ordering::SeqCst)),
        );
        train.merge_switch(REPO).set(true);
        train.set_notices(self.told.clone());
        self.rig.train = train;
    }

    fn redden(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.red.insert(sha.to_string());
        });
    }

    fn hang(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.running.insert(sha.to_string());
        });
    }

    fn settle(&self, sha: &str) {
        self.rig.host.with(|s| {
            s.red.remove(sha);
            s.running.remove(sha);
            s.cancelled.remove(sha);
        });
    }

    fn reruns(&self) -> Vec<String> {
        self.rig.host.with(|s| s.reruns.clone())
    }

    fn level(&self) -> Level {
        autonomy::local_level(self.rig.tmp.path(), REPO).expect("level")
    }

    fn drops(&self) -> usize {
        autonomy::history(self.rig.tmp.path(), Some(REPO))
            .expect("history")
            .iter()
            .filter(|c| c.by.starts_with("delivery train"))
            .count()
    }

    fn phase(&self) -> Option<Phase> {
        store::load(self.rig.tmp.path(), REPO)
            .expect("load")
            .map(|state| state.phase)
    }

    fn hold(&self) -> Option<String> {
        store::load(self.rig.tmp.path(), REPO)
            .expect("load")
            .and_then(|state| state.holds.project)
    }

    fn record(&self) -> Revert {
        revert::ready(self.rig.tmp.path(), REPO)
            .expect("ready")
            .into_iter()
            .next()
            .expect("record")
    }

    fn pulls(&self) -> usize {
        self.rig.host.with(|s| s.revert_pulls.len())
    }

    fn mistakes(&self) -> usize {
        Ledger::new(self.rig.tmp.path()).rows(Some(REPO)).len()
    }

    fn landings(&self) -> usize {
        self.rig.host.with(|s| s.landed.len())
    }

    fn said(&self, start: &str) -> usize {
        self.told
            .lines()
            .iter()
            .filter(|line| line.starts_with(start))
            .count()
    }

    fn nothing_taken_back(&self) {
        assert_eq!(self.pulls(), 0, "{:?}", self.told.lines());
        assert_eq!(self.drops(), 0);
        assert_eq!(self.hold(), None);
        assert_eq!(self.level(), Level::Tiered);
    }
}

#[test]
fn a_landing_that_turns_main_red_twice_is_held_dropped_a_level_and_taken_back() {
    let case = landed("revert-red");
    case.redden("cand1");
    case.cycles(1);
    assert_eq!(case.reruns(), vec!["cand1"]);
    assert_eq!(case.pulls(), 0, "one failure is not yet broken");

    case.cycles(8);
    assert_eq!(case.level(), Level::Ask);
    assert_eq!(case.drops(), 1);
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    assert_eq!(
        case.rig.host.with(|s| s.undos.clone()),
        vec![("cand1".to_string(), "main0".to_string())],
        "the tree of the base on top of the landed commit"
    );
    assert_eq!(
        case.rig.host.with(|s| s.branches.clone()),
        vec![(
            "agent/delivery-revert-1".to_string(),
            "cand1".to_string(),
            "undo-cand1".to_string()
        )]
    );
    assert_eq!(case.rig.main(), "cand2");
    assert_eq!(case.hold(), None, "the hold ends by itself");
    assert_eq!(case.record().seen, Seen::Reverted);
    assert_eq!(
        case.said("broken main failed rust-test after #1 landed, lowered true"),
        1,
        "{:?}",
        case.told.lines()
    );
    assert_eq!(case.said("reverted 900 [1]"), 1);
    assert_eq!(case.said("held"), 0);
    assert_eq!(
        case.said("landed"),
        1,
        "the revert is not told as a landing"
    );
    assert_eq!(case.mistakes(), 1, "one line in the mistake log");
}

#[test]
fn the_hold_names_the_pull_request_and_the_failed_check_until_the_revert_lands() {
    let case = landed("revert-hold");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(6);
    assert_eq!(
        case.hold().as_deref(),
        Some("main failed rust-test after #1 landed")
    );
    assert_eq!(case.landings(), 1);
}

#[test]
fn a_check_that_passes_when_run_again_changes_nothing() {
    let case = landed("revert-flaky");
    case.rig.host.with(|s| {
        s.flaky.insert("cand1".into());
    });
    case.cycles(5);
    assert_eq!(case.reruns().len(), 1);
    case.nothing_taken_back();
}

#[test]
fn a_check_that_still_runs_changes_nothing() {
    let case = landed("revert-running");
    case.hang("cand1");
    case.cycles(5);
    assert!(case.reruns().is_empty());
    case.nothing_taken_back();
}

#[test]
fn a_landing_whose_checks_all_passed_is_not_looked_at_again() {
    let case = landed("revert-green");
    case.cycles(1);
    assert_eq!(case.record().seen, Seen::Green);
    let looks = case.rig.host.with(|s| s.looks);
    case.redden("cand1");
    case.cycles(5);
    assert_eq!(case.rig.host.with(|s| s.looks), looks);
    assert!(case.reruns().is_empty());
    case.nothing_taken_back();
}

#[test]
fn a_landing_older_than_48_hours_is_left_alone() {
    let case = landed("revert-old");
    case.wait(49 * 3600);
    case.redden("cand1");
    case.cycles(5);
    assert!(case.reruns().is_empty());
    case.nothing_taken_back();
}

#[test]
fn a_landing_a_person_approved_is_never_reverted() {
    let case = landed_with("revert-person", Some(vec![1]));
    case.redden("cand1");
    case.cycles(8);
    case.nothing_taken_back();
}

#[test]
fn an_approval_github_could_not_show_at_landing_is_read_again_before_reverting() {
    let case = landed_with("revert-person-late", None);
    case.redden("cand1");
    case.cycles(3);
    assert_eq!(case.pulls(), 0, "nothing while GitHub does not say");
    assert!(case.hold().is_some());

    case.rig
        .host
        .with(|s| s.persons = Some([1].into_iter().collect()));
    case.cycles(5);
    assert_eq!(case.pulls(), 0);
    assert!(case.hold().is_some());
    assert_eq!(case.said("held main failed rust-test"), 1);
    assert_eq!(case.said("broken"), 1);
}

#[test]
fn a_record_of_an_older_version_is_left_alone() {
    let case = landed("revert-older");
    revert::change(case.rig.tmp.path(), REPO, "cand1", |r| r.heads.clear()).expect("change");
    case.redden("cand1");
    case.cycles(5);
    case.nothing_taken_back();
}

#[test]
fn a_check_that_already_failed_before_the_landing_is_handed_to_a_person_and_costs_no_level() {
    let case = case_of("revert-before", 3, true, Some(Vec::new()));
    case.redden("main0");
    case.first_lands();
    case.redden("cand1");
    case.cycles(5);
    assert_eq!(case.pulls(), 0);
    assert_eq!(case.record().seen, Seen::Broken);
    assert!(case.hold().is_some(), "main is broken");
    assert_eq!(case.drops(), 0, "nobody knows whose fault it is");
    assert_eq!(case.level(), Level::Tiered);
    assert_eq!(case.mistakes(), 0);
    let told = case.told.lines();
    let before = told
        .iter()
        .filter(|l| l.contains("failed before the landing too"));
    assert_eq!(before.count(), 1, "{told:?}");
    assert!(!told.iter().any(|l| l.contains("Autonomy")), "{told:?}");
}

#[test]
fn without_a_delivery_app_or_below_phase_3_nothing_is_watched() {
    for (tag, phase, app) in [("revert-noapp", 3, false), ("revert-phase", 2, true)] {
        let case = case_of(tag, phase, app, Some(Vec::new()));
        case.first_lands();
        case.redden("cand1");
        case.cycles(5);
        assert!(case.reruns().is_empty(), "{tag}");
        assert_eq!(case.rig.host.with(|s| s.looks), 0, "{tag}");
        assert_eq!(case.pulls(), 0, "{tag}");
        assert_eq!(case.hold(), None, "{tag}");
    }
}

#[test]
fn when_main_moved_on_the_revert_is_merged_onto_the_new_tip() {
    let case = landed("revert-moved");
    case.rig.host.with(|s| s.main = "other".into());
    case.redden("cand1");
    case.redden("other");
    case.cycles(8);
    assert_eq!(
        case.rig.host.with(|s| s.branches.clone()),
        vec![(
            "agent/delivery-revert-1".to_string(),
            "other".to_string(),
            "undo-cand1".to_string()
        )]
    );
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    assert_eq!(case.hold(), None);
}

#[test]
fn a_main_that_already_passes_again_is_left_as_it_is() {
    let case = landed("revert-fixed");
    case.rig.host.with(|s| s.main = "fixed".into());
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(case.record().seen, Seen::Left);
    case.nothing_taken_back();
}

#[test]
fn a_main_a_person_repaired_meanwhile_is_not_reverted_and_they_are_told_once() {
    let case = landed("revert-repaired");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.rig.host.with(|s| {
        s.landed.push((s.main.clone(), "repaired".to_string()));
        s.main = "repaired".into();
        s.running.clear();
    });
    case.cycles(6);
    assert_eq!(case.rig.main(), "repaired", "{:?}", case.told.lines());
    assert!(case.hold().is_some(), "a person decides");
    let told = case.told.lines();
    let again = told
        .iter()
        .filter(|l| l.contains("passes these checks again"));
    assert_eq!(again.count(), 1, "{told:?}");

    case.redden("repaired");
    case.cycles(6);
    assert_eq!(case.rig.main(), "repaired", "that is another failure");
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.told.lines(), told);
}

#[test]
fn a_check_somebody_runs_again_by_hand_and_that_passes_stops_the_revert() {
    let case = landed("revert-by-rerun");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.settle("cand1");
    case.settle("cand2");
    case.rig.host.with(|s| {
        s.rounds.insert("cand1".into(), 3);
    });
    case.cycles(6);
    assert_eq!(case.rig.main(), "cand1", "{:?}", case.told.lines());
    assert_eq!(case.said("held main failed rust-test"), 1);
}

#[test]
fn a_conflict_holds_the_train_tells_once_and_is_not_tried_again() {
    let case = landed("revert-conflict");
    case.rig.host.with(|s| {
        s.main = "other".into();
        s.revert_conflict = true;
    });
    case.redden("cand1");
    case.redden("other");
    case.cycles(10);
    assert_eq!(case.pulls(), 0);
    assert_eq!(case.rig.host.with(|s| s.branches.len()), 1);
    assert!(case.hold().is_some());
    assert_eq!(case.said("held"), 1, "{:?}", case.told.lines());
    assert_eq!(case.said("broken"), 0);
    assert!(case
        .told
        .lines()
        .iter()
        .any(|l| l.contains("a person has to")));
}

#[test]
fn another_pull_request_gets_no_exception_from_review() {
    let case = landed("revert-foreign");
    case.redden("cand1");
    case.rig.host.with(|s| {
        let mut foreign = pull(9);
        foreign.head = "agent/delivery-revert-9".into();
        foreign.approved_at_head = false;
        foreign.gate_ok = false;
        foreign.priority = true;
        s.ready.push(foreign);
    });
    case.cycles(10);
    let built = case
        .rig
        .host
        .with(|s| s.built.values().flatten().copied().collect::<Vec<u64>>());
    assert!(!built.contains(&9), "{built:?}");
    assert_eq!(case.landings(), 2);
}

#[test]
fn a_revert_branch_somebody_else_pushed_to_is_an_ordinary_pull_request() {
    let case = landed("revert-pushed");
    case.redden("cand1");
    case.hang("cand2");
    case.cycles(4);
    assert_eq!(case.pulls(), 1);
    case.rig.host.with(|s| {
        s.running.clear();
        s.built.clear();
        for pull in &mut s.ready {
            pull.head = "somebody-elses".into();
        }
    });
    case.restart_train_state();
    case.cycles(8);
    assert_eq!(case.landings(), 1, "{:?}", case.told.lines());
}

impl Case {
    fn restart_train_state(&self) {
        store::modify(self.rig.tmp.path(), REPO, |kept| {
            let mut state = kept.expect("kept");
            state.phase = notchling_work::delivery::train::machine::Phase::Idle;
            Ok(state)
        })
        .expect("modify");
    }
}

#[test]
fn a_hold_by_a_person_stays_and_stops_the_revert_too() {
    let case = landed("revert-person-hold");
    store::modify(case.rig.tmp.path(), REPO, |kept| {
        let mut state = kept.expect("kept");
        state.hold_project("I am looking");
        Ok(state)
    })
    .expect("hold");
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(case.hold().as_deref(), Some("I am looking"));
    assert_eq!(case.landings(), 1);
}

#[test]
fn a_level_the_user_set_to_ask_keeps_the_revert_waiting_for_them() {
    let case = landed("revert-ask");
    autonomy::set_local(case.rig.tmp.path(), REPO, Level::Ask, None, "app", 1).expect("level");
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.landings(), 1);
    assert!(case
        .told
        .lines()
        .iter()
        .any(|l| l.contains("Autonomy is Ask")));
}

#[test]
fn a_revert_of_a_path_that_needs_the_maintainer_waits_for_their_approval() {
    let case = landed("revert-maintainer");
    case.rig
        .host
        .with(|s| s.revert_paths = vec!["Cargo.lock".into()]);
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(case.landings(), 1);
    assert!(case
        .told
        .lines()
        .iter()
        .any(|l| l.contains("maintainer's approval")));

    case.rig.host.with(|s| {
        s.persons = Some([900].into_iter().collect());
        for pull in &mut s.ready {
            pull.approved_at_head = true;
        }
    });
    case.cycles(6);
    assert_eq!(case.landings(), 2, "{:?}", case.told.lines());
    assert_eq!(case.hold(), None);
}

#[test]
fn a_revert_whose_checks_fail_is_sent_back_and_a_person_is_told() {
    let case = landed("revert-fails");
    case.rig.host.with(|s| {
        s.culprits.insert(900);
    });
    case.redden("cand1");
    case.cycles(10);
    assert_eq!(case.landings(), 1);
    assert_eq!(case.pulls(), 1);
    assert!(case.hold().is_some());
    assert!(case.record().work.blocked.is_some());
    assert_eq!(case.said("held"), 1, "{:?}", case.told.lines());
}

#[test]
fn a_revert_is_never_reverted() {
    let case = landed("revert-twice");
    case.redden("cand1");
    case.cycles(8);
    assert_eq!(case.landings(), 2);
    case.redden("cand2");
    case.cycles(8);
    assert_eq!(case.pulls(), 1);
    assert_eq!(case.drops(), 1);
    assert_eq!(case.hold(), None);
}

#[path = "train_revert_main_tests.rs"]
mod main_runs;
#[path = "train_revert_restart_tests.rs"]
mod restart;
