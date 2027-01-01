use super::lessons_asks_tests::{apply, card_of};
use super::setup_branch_tests::{set, Set, PIN, POLICY};
use super::setup_lessons_tests::{found, lesson, off, reason_of, save_off, say, FMT, WHY};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_pull_tests::forge;
use super::setup_queue_tests::{git, rig_of, row};
use super::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::pull::pull_card_id;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::consent::Consent;
use notchling_engine::inbox::State;
use notchling_local_api::{ops, ApiError};
use notchling_locale as t;
use notchling_work::checks::card;
use notchling_work::checks::lessons::{Off, Offs};
use notchling_work::checks::upgrades::{job, JobState, Jobs, Row, Unread, FILE};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

fn press(ops: &ChecksOps, path: &str, id: &str, more: Value) -> Result<Value, ApiError> {
    let mut args = json!({"path": path, "lesson": id, "on": false, "reason": WHY});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    ops.call(&app_caller(), ops::CHECKS_LESSONS_SET, &args)
}

fn turn_off(s: &Set, id: &str) -> Result<Value, ApiError> {
    press(&s.ops, &s.r.path(), id, json!({}))
}

fn shown(s: &Set, id: &str) -> Value {
    let args = json!({"path": s.r.path()});
    let list = s.ops.call(&agent_caller(), ops::CHECKS_LESSONS_LIST, &args);
    found(&list.expect("a list"), id)
}

fn saved(r: &Rig) -> Vec<Off> {
    Offs::new(&r.data).of(&r.path()).unwrap()
}

fn change(r: &Rig, id: &str, with: impl FnOnce(&mut Row)) {
    let put = Jobs::new(&r.data).put(&r.path(), job(id).unwrap(), |row| {
        with(row);
        Ok(())
    });
    put.unwrap();
}

fn title(id: &str) -> String {
    super::setup_parts::job_title(job(id).unwrap())
}

fn has_branch(project: &Path, branch: &str) -> bool {
    git(project, &["branch", "--list", branch]).contains(branch)
}

#[test]
fn turning_off_a_ready_job_puts_it_off_and_keeps_its_branch() {
    let s = set("off-ready", &[PIN, POLICY]);
    s.run_all();
    let _forge = forge(&s);
    let (first, last) = (s.order[0].clone(), s.order[1].clone());
    let args = json!({"path": s.r.path(), "job": last});
    let asked = s
        .ops
        .call(&agent_caller(), ops::CHECKS_UPGRADES_PULL, &args)
        .expect("a card");
    let card = pull_card_id(&s.r.path(), &last);
    assert_eq!(asked["card"], card);
    let branch = s.branch(&last);
    let head = s.head(&last);
    change(&s.r, &last, |row| row.leave_setup());
    let seen = ["update-ref", "refs/remotes/origin/seen", head.as_str()];
    git(&s.r.project, &seen);
    let reply = turn_off(&s, &last).expect("off");
    assert_eq!(reply["lesson"]["state"], "off", "{reply}");
    let after = row(&s.r, &last);
    assert_eq!(after.state, JobState::Declined);
    assert!(has_branch(&s.r.project, &branch), "{branch}");
    let folder = after.builder.unwrap().folder;
    assert!(Path::new(&folder).exists(), "{folder}");
    assert_eq!(row(&s.r, &first).state, JobState::Filled, "left alone");
    let item = s.inbox().own_item(&card);
    assert!(item.is_none_or(|item| item.state != State::Open));
}

#[test]
fn the_other_jobs_of_the_setup_stay_ready_and_say_what_their_branch_holds() {
    let s = set("off-under", &[PIN, POLICY]);
    s.run_all();
    let forge = forge(&s);
    let (first, last) = (s.order[0].clone(), s.order[1].clone());
    turn_off(&s, &first).expect("off");
    let branch = s.branch(&last);
    let said = t::settings::checks_upgrades_also_holds(&branch, &first);
    let runs = s.list()["runs"].clone();
    let run = runs.as_array().unwrap().iter().find(|r| r["job"] == last);
    assert_eq!(run.unwrap()["error"], said);
    s.answer(&last, "open").expect("its pull request opens");
    assert_eq!(forge.count(), 1);
    assert_eq!(row(&s.r, &first).state, JobState::Declined);
}

#[test]
fn a_job_whose_pull_request_is_open_names_it_and_stays() {
    let s = set("off-pull", &[PIN, POLICY]);
    s.run_all();
    let _forge = forge(&s);
    s.answer(&s.order[1], "open").expect("opened");
    for id in &s.order {
        let refused = turn_off(&s, id).unwrap_err();
        let said = t::settings::checks_lessons_pull_open(&title(id), "77");
        assert_eq!(refused.message, said);
        assert_eq!(reason_of(&refused), Some("pull_open"));
        let row = shown(&s, id);
        assert_eq!(
            (&row["state"], &row["pull"]),
            (&json!("offered"), &json!(77))
        );
    }
    assert!(saved(&s.r).is_empty());
}

#[test]
fn a_pull_request_that_was_not_recorded_counts_as_open() {
    let s = set("off-unsaved", &[PIN, POLICY]);
    s.run_all();
    let forge = forge(&s);
    let blocker = s.r.data.join(FILE).with_extension("json.tmp");
    let full = blocker.clone();
    forge.then(move || std::fs::create_dir(&full).unwrap());
    s.answer(&s.order[1], "open").unwrap_err();
    std::fs::remove_dir(&blocker).unwrap();
    for id in &s.order {
        let refused = turn_off(&s, id).unwrap_err();
        assert_eq!(reason_of(&refused), Some("pull_open"), "{refused:?}");
        assert!(refused.message.contains("#77"), "{refused:?}");
    }
    assert!(saved(&s.r).is_empty());
}

#[test]
fn nothing_is_turned_off_while_its_pull_request_opens() {
    let s = set("off-opening", &[PIN, POLICY]);
    s.run_all();
    let forge = forge(&s);
    let told = Arc::new(Mutex::new(None));
    let (ops, path, id) = (s.ops.clone(), s.r.path(), s.order[0].clone());
    let tell = told.clone();
    forge.then(move || {
        *tell.lock().unwrap() = Some(press(&ops, &path, &id, json!({})));
    });
    s.answer(&s.order[1], "open").expect("opened and recorded");
    let refused = told.lock().unwrap().take().unwrap().unwrap_err();
    assert_eq!(refused.message, t::settings::checks_lessons_busy());
    assert!(saved(&s.r).is_empty(), "the Off was taken back");
    for id in &s.order {
        assert_eq!(row(&s.r, id).state, JobState::Filled);
    }
}

#[test]
fn a_commit_that_is_not_read_yet_counts_as_running() {
    let s = set("off-unjudged", &[PIN, POLICY]);
    s.run_all();
    let id = s.order[1].clone();
    change(&s.r, &id, |row| {
        row.state = JobState::Failed;
        row.unread = Some(Unread { base: None });
    });
    assert_eq!(shown(&s, &id)["job"], "running");
    let refused = turn_off(&s, &id).unwrap_err();
    assert_eq!(reason_of(&refused), Some("running"));
    assert_eq!(refused.message, t::settings::checks_upgrades_busy());
    assert!(saved(&s.r).is_empty());
    assert!(row(&s.r, &id).to_judge(), "it is still judged later");
}

#[test]
fn a_press_on_an_old_page_changes_nothing() {
    let r = rig_of("off-stale", &FakeBuilder::new(0, Gate::open()), false);
    let seen = lesson(&r, FMT)["expected"].clone();
    assert_eq!(seen["state"], "offered", "{seen}");
    let more = json!({"on": false, "reason": "by an agent", "byAgent": true});
    say(&r, FMT, more).expect("off");
    let old = json!({"on": false, "reason": WHY, "expected": seen});
    let refused = say(&r, FMT, old).unwrap_err();
    assert_eq!(reason_of(&refused), Some("stale"));
    let kept = saved(&r);
    let kept = (kept[0].reason.as_str(), kept[0].by_agent);
    assert_eq!(kept, ("by an agent", true));
    let now = lesson(&r, FMT)["expected"].clone();
    say(&r, FMT, json!({"on": true, "expected": now})).expect("on");
    assert!(saved(&r).is_empty());
}

#[test]
fn a_job_that_became_ready_makes_the_page_old() {
    let s = set("off-became-ready", &[PIN, POLICY]);
    let id = s.order[0].clone();
    let before = shown(&s, &id)["expected"].clone();
    s.run_all();
    let now = shown(&s, &id)["expected"].clone();
    assert_ne!(before, now);
    let old = press(&s.ops, &s.r.path(), &id, json!({"expected": before}));
    assert_eq!(reason_of(&old.unwrap_err()), Some("stale"));
    press(&s.ops, &s.r.path(), &id, json!({"expected": now})).expect("off");
}

fn ask(asks: &ChecksAsks, path: &str, id: &str) -> Result<Value, ApiError> {
    let args = json!({"path": path, "lesson": id, "on": false, "consent": {"reason": WHY}});
    asks.call(&agent_caller(), ops::CHECKS_LESSONS_REQUEST_SET, &args)
}

#[test]
fn the_card_says_what_happens_to_the_finished_work() {
    let mut s = set("off-card-ready", &[PIN, POLICY]);
    s.run_all();
    s.r.checks = s.ops.clone();
    s.r.asks = ChecksAsks::new(s.r.consent.clone(), s.ops.clone());
    let lines = |row: &Consent| -> Vec<String> {
        let facts = row.facts.as_array().unwrap().iter();
        facts
            .map(|f| f["line"].as_str().unwrap().to_string())
            .collect()
    };
    let id = s.order[1].clone();
    let card = card_of(&s.r, &ask(&s.r.asks, &s.r.path(), &id).expect("a card"));
    assert!(lines(&card).contains(&"consent-checks-lesson-ready".to_string()));
    let other = card_of(&s.r, &ask(&s.r.asks, &s.r.path(), FMT).expect("a card"));
    assert!(!lines(&other).contains(&"consent-checks-lesson-ready".to_string()));
    let mut args = card.change["apply"]["args"].clone();
    args["consentId"] = json!(card.id);
    apply(&s.r, &args).expect("allowed");
    assert_eq!(row(&s.r, &id).state, JobState::Declined);
    assert!(has_branch(&s.r.project, &s.branch(&id)));
    assert!(saved(&s.r)[0].by_agent);
}

#[test]
fn a_path_the_card_cannot_show_is_refused_before_the_card() {
    let r = rig_of("off-path", &FakeBuilder::new(0, Gate::open()), false);
    for name in [
        "x".repeat(200),
        "shop\nweb".into(),
        "shop\u{200b}web".into(),
    ] {
        let long = "y".repeat(card::PROJECT - 190);
        let root = r.home.join(long).join(name);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::copy(r.project.join("Cargo.toml"), root.join("Cargo.toml")).unwrap();
        let path = root.display().to_string();
        let refused = ask(&r.asks, &path, FMT).unwrap_err();
        assert_eq!(reason_of(&refused), Some("too_long"), "{refused:?}");
        assert_eq!(refused.message, t::settings::checks_lessons_unshown());
        press(&r.checks, &path, FMT, json!({})).expect("the user can, in Settings");
    }
    ask(&r.asks, &r.path(), FMT).expect("a plain path is asked");
}

#[test]
fn a_change_reads_the_project_once() {
    let r = rig_of("off-once", &FakeBuilder::new(0, Gate::open()), false);
    let reads = || r.trees.read.swap(0, Ordering::SeqCst);
    reads();
    off(&r, FMT);
    assert_eq!(reads(), 1, "Turn Off");
    say(&r, FMT, json!({"on": true})).expect("on");
    assert_eq!(reads(), 1, "Turn On");
    let card = card_of(&r, &ask(&r.asks, &r.path(), FMT).expect("a card"));
    let mut args = card.change["apply"]["args"].clone();
    args["consentId"] = json!(card.id);
    reads();
    apply(&r, &args).expect("allowed");
    assert_eq!(reads(), 1, "Allow");
}

fn off_row(r: &Rig, id: &str) -> Off {
    Off {
        project: r.path(),
        lesson: id.to_string(),
        rev: 1,
        reason: "late".to_string(),
        at_ms: 9,
        by_agent: false,
    }
}

#[test]
fn a_job_that_started_meanwhile_takes_the_off_back() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("off-started", &builder, true);
    let started = r.checks.start_job(&r.path(), job(FMT).unwrap(), None);
    started.expect("started");
    builder.gate.wait_entered(1);
    let offs = r.checks.upgrades.offs.as_ref().unwrap();
    let refused = r.checks.turn_off(offs, off_row(&r, FMT)).unwrap_err();
    assert_eq!(reason_of(&refused), Some("running"));
    assert!(saved(&r).is_empty());
    save_off(&r.data, &r.path(), FMT);
    r.checks.turn_off(offs, off_row(&r, FMT)).unwrap_err();
    assert_eq!(saved(&r)[0].reason, WHY, "the one before it is back");
    builder.gate.release();
    r.wait_builder();
}

#[test]
fn a_job_that_could_not_be_put_off_is_said_and_keeps_the_lesson() {
    let s = set("off-unsaved-job", &[PIN, POLICY]);
    s.run_all();
    let id = s.order[1].clone();
    let blocker = s.r.data.join(FILE).with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    let refused = turn_off(&s, &id).unwrap_err();
    assert!(!refused.message.is_empty());
    assert!(saved(&s.r).is_empty(), "no Off over a job that goes on");
    std::fs::remove_dir(&blocker).unwrap();
    assert_eq!(row(&s.r, &id).state, JobState::Filled);
    turn_off(&s, &id).expect("the next try works");
}
