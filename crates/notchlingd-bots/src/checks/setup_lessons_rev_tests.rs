use super::setup_lessons_tests::{
    found, lesson, list_at, off, parts, reason_of, save_off, say, DENY, FMT, WHY,
};
use super::setup_parts_review_tests::{part_of, FakeBuilder, Gate, Rig};
use super::setup_queue_tests::{allow, git, part, real_rig, rig_of, row};
use super::setup_room_tests::waiting;
use crate::checks_mistakes_build::GitWorktrees;
use crate::checks_upgrades::card_id;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::inbox::State;
use notchling_local_api::ops;
use notchling_locale as t;
use notchling_work::checks::lessons::{Off, Offs, FILE};
use notchling_work::checks::upgrades::testkit::raise;
use notchling_work::checks::upgrades::{job, JobState};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn start_card(r: &Rig, path: &str, id: &str) -> Value {
    let args = json!({"path": path, "job": id});
    r.checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_START, &args)
        .expect("a card")
}

fn card(r: &Rig, path: &str, id: &str) -> (State, String) {
    let id = card_id(path, id);
    let inbox = r.checks.gate.inbox.get().unwrap();
    let item = inbox.items().into_iter().find(|i| i.id == id);
    let item = item.expect("the card");
    (item.state, item.detail)
}

pub(super) fn beside(r: &Rig) -> String {
    let beside = r.project.with_file_name("beside");
    let folder = beside.display().to_string();
    let args = ["worktree", "add", "-q", "-b", "side", &folder, "main"];
    git(&r.project, &args);
    let real = std::fs::canonicalize(&beside).unwrap();
    real.display().to_string()
}

#[test]
fn a_part_says_the_rev_of_its_lesson() {
    let r = rig_of(
        "lessons-spec-rev",
        &FakeBuilder::new(0, Gate::open()),
        false,
    );
    let _raised = raise(FMT, 2);
    let shown = parts(&r, json!({"parts": [part(FMT), part(DENY)]}));
    let rev = |id: &str| part_of(&json!(shown), &part(id))["rev"].clone();
    assert_eq!((rev(FMT), rev(DENY)), (json!(2), json!(1)));
}

#[test]
fn a_card_from_before_a_change_starts_nothing() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-old-card", &builder, true);
    let wanted = json!([part(FMT), part(DENY)]);
    let reply = r.request(json!({ "parts": wanted })).expect("a card");
    let _raised = raise(FMT, 2);
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r.allow_parts(id, wanted).expect("apply");
    let fmt = part_of(&applied["parts"], &part(FMT));
    assert_eq!(
        (&fmt["state"], &fmt["reason"]),
        (&json!("skipped"), &json!("stale"))
    );
    r.wait_builder();
    assert!(waiting(&r).iter().all(|w| w.job != FMT));
    assert!(row_state(&r).is_none());
}

#[test]
fn a_job_that_waited_since_before_a_change_is_dropped() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-old-row", &builder, false);
    allow(&r, &[FMT]);
    assert_eq!(waiting(&r)[0].rev, 1);
    let _raised = raise(FMT, 2);
    r.acting.store(true, Ordering::SeqCst);
    r.checks.pump_setup_queue(&r.path());
    r.wait_builder();
    assert!(builder.jobs().is_empty());
    assert!(waiting(&r).is_empty());
    let why = row(&r, FMT).error.unwrap_or_default();
    assert!(why.contains("changed since"), "{why}");
}

#[test]
fn a_changed_small_lesson_that_was_off_is_shown_and_not_ticked() {
    let r = rig_of(
        "lessons-unticked",
        &FakeBuilder::new(0, Gate::open()),
        false,
    );
    let ticked = |id: &str| {
        let shown = parts(&r, json!({"withParts": true}));
        part_of(&json!(shown), &part(id))["ticked"].clone()
    };
    assert_eq!(ticked(FMT), true);
    off(&r, FMT);
    let _raised = raise(FMT, 2);
    assert_eq!(ticked(FMT), false);
}

#[test]
fn a_changed_lesson_says_the_old_reason_on_its_card_and_in_the_list() {
    let r = rig_of("lessons-was", &FakeBuilder::new(0, Gate::open()), false);
    off(&r, FMT);
    let _raised = raise(FMT, 2);
    let args = json!({"path": r.path()});
    let list = r
        .checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect("upgrades");
    let rows = list["jobs"].as_array().unwrap();
    let of = |id: &str| rows.iter().find(|j| j["id"] == id).unwrap().clone();
    assert_eq!(of(FMT)["was"], json!({"reason": WHY, "rev": 1}));
    assert!(of(DENY).get("was").is_none(), "{list}");
    start_card(&r, &r.path(), FMT);
    start_card(&r, &r.path(), DENY);
    let was = t::settings::checks_lessons_was_off(WHY);
    assert!(card(&r, &r.path(), FMT).1.contains(&was));
    assert!(!card(&r, &r.path(), DENY).1.contains(&was));
}

#[test]
fn an_off_takes_back_the_start_cards_of_every_worktree() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = real_rig("lessons-cards", &[], &builder, true);
    r.checks = r.linked(builder.clone(), Arc::new(|| true), Arc::new(GitWorktrees));
    let at = beside(&r);
    for path in [&r.path(), &at] {
        start_card(&r, path, FMT);
        assert_eq!(card(&r, path, FMT).0, State::Open);
    }
    start_card(&r, &at, DENY);
    off(&r, FMT);
    for path in [&r.path(), &at] {
        assert_ne!(card(&r, path, FMT).0, State::Open, "{path}");
    }
    assert_eq!(card(&r, &at, DENY).0, State::Open);
}

#[test]
fn a_builder_in_a_worktree_keeps_the_lesson_on_offer() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let mut r = real_rig("lessons-tree-runs", &[], &builder, true);
    r.checks = r.linked(builder.clone(), Arc::new(|| true), Arc::new(GitWorktrees));
    let at = beside(&r);
    r.checks
        .start_job(&at, job(FMT).unwrap(), None)
        .expect("started");
    builder.gate.wait_entered(1);
    let refused = say(&r, FMT, json!({"on": false, "reason": WHY})).unwrap_err();
    assert_eq!(reason_of(&refused), Some("running"));
    assert_eq!(lesson(&r, FMT)["job"], "running");
    assert_eq!(found(&list_at(&r, &at).unwrap(), FMT)["job"], "running");
    builder.gate.release();
    r.wait_builder();
}

#[test]
fn a_file_damaged_while_the_folder_is_made_keeps_the_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-late-read", &builder, false);
    allow(&r, &[FMT]);
    r.acting.store(true, Ordering::SeqCst);
    r.trees.adding.hold();
    let file = r.data.join(FILE);
    std::thread::scope(|scope| {
        scope.spawn(|| r.checks.resume_setup_queues());
        r.trees.adding.wait_entered(1);
        std::fs::write(&file, "[{").unwrap();
        r.trees.adding.release();
    });
    r.wait_builder();
    assert!(builder.jobs().is_empty());
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1, "the yes is kept");
    assert!(kept[0].error.as_ref().unwrap().contains("does not parse"));
    assert!(r.trees.branches.lock().unwrap().is_empty());
    assert_ne!(row_state(&r), Some(JobState::Running));
}

fn row_state(r: &Rig) -> Option<JobState> {
    let jobs = notchling_work::checks::upgrades::Jobs::new(&r.data);
    jobs.get(&r.path(), FMT).map(|row| row.state)
}

#[test]
fn turn_on_takes_away_an_off_whose_lesson_is_gone() {
    let r = rig_of("lessons-gone", &FakeBuilder::new(0, Gate::open()), false);
    let gone = "rust.long-gone";
    let refused = say(&r, gone, json!({"on": true})).unwrap_err();
    assert_eq!(reason_of(&refused), Some("unknown_lesson"));
    save_off(&r.data, &r.path(), gone);
    let refused = say(&r, gone, json!({"on": false, "reason": WHY})).unwrap_err();
    assert_eq!(reason_of(&refused), Some("unknown_lesson"));
    let reply = say(&r, gone, json!({"on": true})).expect("on");
    assert_eq!(
        (&reply["id"], &reply["lesson"]),
        (&json!(gone), &json!(null))
    );
    let left: Vec<Off> = Offs::new(&r.data).of(&r.path()).unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert!(say(&r, gone, json!({"on": true})).is_err());
}

#[test]
fn a_lesson_that_cannot_be_told_names_the_file() {
    let more = [(
        ".gitlab-ci.yml",
        "include: shared.yml\nformat:\n  script:\n    - cargo fmt --check\n",
    )];
    let r = real_rig(
        "lessons-elsewhere",
        &more,
        &FakeBuilder::new(0, Gate::open()),
        false,
    );
    let limit = lesson(&r, "tests.time-limit");
    assert_eq!(
        (&limit["state"], &limit["unread"]),
        (&json!("unknown"), &json!(".gitlab-ci.yml"))
    );
    let args = json!({"path": r.path(), "lesson": "tests.time-limit", "on": true});
    let set = r.checks.call(&app_caller(), ops::CHECKS_LESSONS_SET, &args);
    assert_eq!(set.expect("on")["lesson"]["state"], "unknown");
}
