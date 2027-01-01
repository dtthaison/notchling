use super::setup_branch_tests::{set, PIN, POLICY};
use super::setup_parts_review_tests::{part_of, rig_with, rust_files, FakeBuilder, Gate, Rig};
use super::setup_queue_tests::{allow, git, part, real_rig, rig_of, row};
use super::setup_room_tests::waiting;
use crate::checks_mistakes_build::GitWorktrees;
use crate::checks_ops::SCORECARDS_FILE;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, OpSpec};
use notchling_locale as t;
use notchling_work::checks::item_title;
use notchling_work::checks::lessons::{Off, Offs, FILE, MAX_REASON};
use notchling_work::checks::model::DETECTOR_VERSION;
use notchling_work::checks::runner::Verdict;
use notchling_work::checks::upgrades::{job, JobState, Jobs};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(super) const FMT: &str = "rust.rustfmt";
pub(super) const DENY: &str = "rust.clippy-deny";
const SETS: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["cargo","check"]}]}},"env":{"pass":["PATH"]}}"#;
pub(super) const WHY: &str = "we format by hand";

pub(super) fn list_at(r: &Rig, path: &str) -> Result<Value, ApiError> {
    r.checks.call(
        &agent_caller(),
        ops::CHECKS_LESSONS_LIST,
        &json!({ "path": path }),
    )
}

pub(super) fn lesson(r: &Rig, id: &str) -> Value {
    let list = list_at(r, &r.path()).expect("a list");
    found(&list, id)
}

pub(super) fn found(list: &Value, id: &str) -> Value {
    let mut rows = list["lessons"].as_array().expect("lessons").iter();
    rows.find(|l| l["id"] == id)
        .unwrap_or_else(|| panic!("{id} in {list}"))
        .clone()
}

pub(super) fn say(r: &Rig, id: &str, more: Value) -> Result<Value, ApiError> {
    let mut args = json!({"path": r.path(), "lesson": id});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    r.checks.call(&app_caller(), ops::CHECKS_LESSONS_SET, &args)
}

pub(super) fn off(r: &Rig, id: &str) -> Value {
    say(r, id, json!({"on": false, "reason": WHY})).expect("off")
}

pub(super) fn reason_of(error: &ApiError) -> Option<&str> {
    error.data.as_ref()?["reason"].as_str()
}

fn upgrade_ids(r: &Rig) -> Vec<String> {
    let args = json!({"path": r.path()});
    let list = r
        .checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect("upgrades");
    let jobs = list["jobs"].as_array().unwrap().iter();
    jobs.map(|j| j["id"].as_str().unwrap().to_string())
        .collect()
}

pub(super) fn parts(r: &Rig, args: Value) -> Vec<Value> {
    let reply = r.request(args).expect("a card");
    let id = reply["request"]["id"].as_str().unwrap();
    let parts = r.consent.get_row(id).unwrap().parts.unwrap();
    parts.as_array().unwrap().clone()
}

fn said_to_rev_zero(r: &Rig) {
    let file = r.data.join(FILE);
    let mut rows: Vec<Value> = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for row in &mut rows {
        row["rev"] = json!(0);
    }
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
}

pub(super) fn save_off(data: &Path, project: &str, id: &str) {
    Offs::new(data)
        .set(Off {
            project: project.to_string(),
            lesson: id.to_string(),
            rev: 1,
            reason: WHY.to_string(),
            at_ms: 5,
            by_agent: false,
        })
        .unwrap();
}

#[test]
fn the_list_names_each_lesson_with_its_state_title_and_why() {
    let mut files = rust_files();
    files.push(("rustfmt.toml", "max_width = 100\n"));
    files.push(("web/package.json", "{\"name\": \"web\"}"));
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_with("lessons-list", &files, builder, false, Verdict::Pass, true);
    let reply = off(&r, "ts.strict");
    assert_eq!(reply["lesson"]["state"], "off", "{reply}");
    let list = list_at(&r, &r.path()).expect("a list");
    assert_eq!(list["project"], r.path());
    assert!(list.get("unread").is_none(), "{list}");
    let fmt = found(&list, FMT);
    assert_eq!(
        (&fmt["state"], &fmt["stack"]),
        (&json!("on"), &json!("rust"))
    );
    assert_eq!(found(&list, "ts.prettier")["state"], "offered");
    let strict = found(&list, "ts.strict");
    assert_eq!(strict, reply["lesson"]);
    assert_eq!(strict["reason"], WHY);
    assert_eq!(strict["offMs"], 1_000_000);
    assert_eq!(strict["offRev"], 1);
    let title = super::setup_parts::job_title(job("ts.strict").unwrap());
    assert_eq!(strict["title"], title);
    let why = t::consent::checks_setup_job_why_types();
    assert_eq!(strict["why"], why, "the builder's brief is never shown");
    let ids = |l: &Value| l["id"].as_str().unwrap().to_string();
    let rows = list["lessons"].as_array().unwrap();
    assert!(!rows.iter().any(|l| ids(l).starts_with("go.")), "{list}");
}

#[test]
fn an_agent_reads_the_list_and_only_the_user_changes_it() {
    let r = rig_of("lessons-tier", &FakeBuilder::new(0, Gate::open()), false);
    let spec = |op: &str| r.checks.spec(op);
    assert_eq!(spec(ops::CHECKS_LESSONS_LIST), Some(OpSpec::AGENT_READ));
    assert_eq!(spec(ops::CHECKS_LESSONS_SET), Some(OpSpec::APP));
    assert_eq!(
        spec(ops::CHECKS_LESSONS_SET),
        spec(ops::CHECKS_MISTAKES_ANSWER)
    );
}

#[test]
fn an_off_lesson_is_not_offered_ticked_or_started() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-off", &builder, true);
    assert!(upgrade_ids(&r).contains(&FMT.to_string()));
    off(&r, FMT);
    assert!(!upgrade_ids(&r).contains(&FMT.to_string()));
    let shown = parts(&r, json!({"withParts": true}));
    assert!(shown.iter().any(|p| p["id"] == part(DENY)), "{shown:?}");
    assert!(shown.iter().all(|p| p["id"] != part(FMT)), "{shown:?}");
    let title = super::setup_parts::job_title(job(FMT).unwrap());
    let because = t::settings::checks_lessons_off_because(WHY);
    let said = t::settings::checks_lessons_refused(&title, &because);
    let refused = r.request(json!({"parts": [part(FMT)]})).unwrap_err();
    assert_eq!(refused.message, said);
    assert_eq!(reason_of(&refused), Some("lesson_off"));
    let args = json!({"path": r.path(), "job": FMT});
    let asked = r
        .checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_START, &args)
        .unwrap_err();
    assert_eq!(
        (&asked.message, reason_of(&asked)),
        (&said, Some("lesson_off"))
    );
    let args = json!({"path": r.path(), "job": FMT, "answer": "start"});
    let started = r
        .checks
        .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args)
        .unwrap_err();
    assert_eq!(started.message, said);
    assert!(builder.jobs().is_empty());
    assert!(Jobs::new(&r.data).get(&r.path(), FMT).is_none());
}

#[test]
fn a_lesson_turned_off_after_the_card_was_shown_is_skipped() {
    let r = rig_of("lessons-late", &FakeBuilder::new(0, Gate::open()), false);
    let wanted = json!([part(FMT), part(DENY)]);
    let reply = r.request(json!({ "parts": wanted })).expect("a card");
    off(&r, FMT);
    let id = reply["request"]["id"].as_str().unwrap();
    let applied = r.allow_parts(id, wanted).expect("apply");
    let fmt = part_of(&applied["parts"], &part(FMT));
    assert_eq!(
        (&fmt["state"], &fmt["reason"]),
        (&json!("skipped"), &json!("off"))
    );
    assert!(fmt["error"].as_str().unwrap().contains(WHY), "{fmt}");
    assert_eq!(part_of(&applied["parts"], &part(DENY))["state"], "queued");
}

#[test]
fn turning_off_takes_a_waiting_job_out_of_the_queue() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-waiting", &builder, false);
    allow(&r, &[FMT, DENY]);
    assert_eq!(lesson(&r, FMT)["job"], "waiting");
    off(&r, FMT);
    let left: Vec<String> = waiting(&r).into_iter().map(|w| w.job).collect();
    assert_eq!(left, [DENY]);
    assert!(lesson(&r, FMT).get("job").is_none());
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1, "{:?}", builder.jobs());
}

#[test]
fn a_job_that_waits_while_its_lesson_is_off_is_dropped_not_started() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-pump", &builder, false);
    allow(&r, &[FMT]);
    save_off(&r.data, &r.path(), FMT);
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert!(builder.jobs().is_empty());
    assert!(waiting(&r).is_empty());
    let why = row(&r, FMT).error.unwrap_or_default();
    assert!(why.contains(WHY), "{why}");
}

#[test]
fn a_lesson_turned_off_while_its_folder_is_made_does_not_start() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-race", &builder, true);
    r.trees.adding.hold();
    let refused = std::thread::scope(|scope| {
        let starts = scope.spawn(|| r.checks.start_job(&r.path(), job(FMT).unwrap(), None));
        r.trees.adding.wait_entered(1);
        save_off(&r.data, &r.path(), FMT);
        r.trees.adding.release();
        starts.join().unwrap().unwrap_err()
    });
    assert!(refused.message.contains(WHY), "{refused:?}");
    assert!(builder.jobs().is_empty());
    assert!(r.trees.branches.lock().unwrap().is_empty());
}

#[test]
fn a_lesson_whose_builder_runs_cannot_be_turned_off() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("lessons-busy", &builder, true);
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("started");
    builder.gate.wait_entered(1);
    let refused = say(&r, FMT, json!({"on": false, "reason": WHY})).unwrap_err();
    assert_eq!(refused.message, t::settings::checks_upgrades_busy());
    let shown = lesson(&r, FMT);
    assert_eq!(
        (&shown["state"], &shown["job"]),
        (&json!("offered"), &json!("running"))
    );
    builder.gate.release();
    r.wait_builder();
}

#[test]
fn turn_on_only_takes_the_off_away() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-on", &builder, true);
    off(&r, FMT);
    for _ in 0..2 {
        let reply = say(&r, FMT, json!({"on": true})).expect("on");
        assert_eq!(reply["lesson"]["state"], "offered", "{reply}");
        assert!(reply["lesson"].get("reason").is_none(), "{reply}");
    }
    assert!(builder.jobs().is_empty() && waiting(&r).is_empty());
    assert!(upgrade_ids(&r).contains(&FMT.to_string()));
    off(&r, FMT);
    std::fs::write(r.project.join("rustfmt.toml"), "max_width = 100\n").unwrap();
    assert_eq!(lesson(&r, FMT)["state"], "on");
    let refused = say(&r, FMT, json!({"on": false, "reason": WHY})).unwrap_err();
    assert_eq!(reason_of(&refused), Some("already_on"));
}

#[test]
fn a_changed_lesson_is_offered_again_with_the_old_reason() {
    let r = rig_of("lessons-rev", &FakeBuilder::new(0, Gate::open()), true);
    off(&r, FMT);
    said_to_rev_zero(&r);
    let again = lesson(&r, FMT);
    assert_eq!(again["state"], "offered");
    assert_eq!(again["was"], json!({"reason": WHY, "rev": 0}));
    assert!(again.get("reason").is_none(), "{again}");
    let shown = parts(&r, json!({"parts": [part(FMT)]}));
    let why = shown[0]["why"].as_str().unwrap();
    assert!(
        why.contains(&t::settings::checks_lessons_was_off(WHY)),
        "{why}"
    );
    assert_eq!(shown[0]["rev"], 1);
    off(&r, FMT);
    let now = lesson(&r, FMT);
    assert_eq!((&now["state"], &now["offRev"]), (&json!("off"), &json!(1)));
    assert!(now.get("was").is_none(), "{now}");
}

#[test]
fn a_reason_is_needed_cut_and_kept_on_one_line() {
    let r = rig_of("lessons-reason", &FakeBuilder::new(0, Gate::open()), false);
    for given in [
        json!({"on": false}),
        json!({"on": false, "reason": " \n\u{200b} "}),
    ] {
        let refused = say(&r, FMT, given).unwrap_err();
        assert_eq!(refused.message, t::settings::checks_lessons_needs_reason());
        assert_eq!(reason_of(&refused), Some("reason_required"));
    }
    let long = format!("<b>no</b>\n\u{202e}{}", "x".repeat(400));
    let reply = say(&r, FMT, json!({"on": false, "reason": long})).expect("off");
    let kept = reply["lesson"]["reason"].as_str().unwrap();
    assert!(kept.starts_with("<b>no</b> "), "kept as written: {kept}");
    assert!(kept.chars().count() <= MAX_REASON, "{kept}");
    assert!(!kept.chars().any(|c| c.is_control() || c == '\u{202e}'));
    let unknown = say(&r, "rust.nothing", json!({"on": true})).unwrap_err();
    assert_eq!(reason_of(&unknown), Some("unknown_lesson"));
    let elsewhere = say(&r, "go.golangci", json!({"on": false, "reason": WHY})).unwrap_err();
    assert_eq!(reason_of(&elsewhere), Some("does_not_fit"));
    assert!(say(&r, FMT, json!({"on": "no"})).is_err());
}

#[test]
fn a_damaged_file_stops_everything_that_needs_it_and_is_left_as_it_is() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("lessons-damaged", &builder, false);
    allow(&r, &[FMT]);
    let file = r.data.join(FILE);
    std::fs::write(&file, "[{\"project\": ").unwrap();
    let broken = |error: ApiError| {
        assert!(error.message.contains("does not parse"), "{error:?}");
    };
    broken(list_at(&r, &r.path()).unwrap_err());
    broken(say(&r, DENY, json!({"on": false, "reason": WHY})).unwrap_err());
    broken(say(&r, DENY, json!({"on": true})).unwrap_err());
    broken(r.request(json!({"withParts": true})).unwrap_err());
    let args = json!({"path": r.path(), "job": DENY, "answer": "start"});
    let started = r
        .checks
        .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args);
    broken(started.unwrap_err());
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert!(builder.jobs().is_empty());
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1, "the yes is kept");
    assert!(kept[0].error.as_ref().unwrap().contains("does not parse"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[{\"project\": ");
    std::fs::remove_file(&file).unwrap();
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
}

#[test]
fn an_off_holds_in_every_worktree_of_its_project_and_in_no_other() {
    let builder = FakeBuilder::new(0, Gate::open());
    let sets = [(".notchling/checks.json", SETS)];
    let mut r = real_rig("lessons-trees", &sets, &builder, true);
    r.checks = r.linked(builder.clone(), Arc::new(|| true), Arc::new(GitWorktrees));
    let beside = r.project.with_file_name("beside");
    let folder = beside.display().to_string();
    git(
        &r.project,
        &["worktree", "add", "-q", "-b", "side", &folder, "main"],
    );
    let beside = std::fs::canonicalize(&beside).unwrap();
    let at = beside.display().to_string();
    let args = json!({"path": at, "lesson": FMT, "on": false, "reason": WHY});
    r.checks
        .call(&app_caller(), ops::CHECKS_LESSONS_SET, &args)
        .expect("off");
    assert_eq!(lesson(&r, FMT)["state"], "off");
    assert_eq!(found(&list_at(&r, &at).unwrap(), FMT)["reason"], WHY);
    let started = r.checks.start_job(&at, job(FMT).unwrap(), None);
    assert!(started.unwrap_err().message.contains(WHY));
    say(&r, FMT, json!({"on": true})).expect("on");
    assert_eq!(found(&list_at(&r, &at).unwrap(), FMT)["state"], "offered");
    off(&r, FMT);
    let started = r.checks.start_job(&at, job(FMT).unwrap(), None);
    assert!(started.unwrap_err().message.contains(WHY));
    let args = json!({"path": at, "parts": [part(FMT)], "consent": {"reason": "set up"}});
    let asked = r
        .asks
        .call(&agent_caller(), ops::CHECKS_SETUP_REQUEST, &args)
        .unwrap_err();
    assert_eq!(reason_of(&asked), Some("lesson_off"), "{asked:?}");
    let other = r.home.join("other");
    std::fs::create_dir_all(other.join("src")).unwrap();
    let files = rust_files().into_iter();
    for (name, text) in files.filter(|(name, _)| !name.starts_with(".git")) {
        let path = other.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let elsewhere = list_at(&r, &other.display().to_string()).unwrap();
    assert_eq!(found(&elsewhere, FMT)["state"], "offered");
}

#[test]
fn files_that_cannot_be_read_are_never_shown_as_on() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = real_rig(
        "lessons-unread",
        &[("rustfmt.toml", "max_width = 100\n")],
        &builder,
        false,
    );
    off(&r, DENY);
    assert_eq!(lesson(&r, FMT)["state"], "on");
    r.checks
        .call(
            &agent_caller(),
            ops::CHECKS_SCAN,
            &json!({"path": r.path()}),
        )
        .expect("scan");
    let objects = r.project.join(".git/objects");
    std::fs::rename(&objects, r.project.join(".git/away")).unwrap();
    std::fs::create_dir(&objects).unwrap();
    let list = list_at(&r, &r.path()).expect("a list");
    assert!(!list["unread"].as_str().unwrap().is_empty());
    assert_eq!(found(&list, FMT)["state"], "unknown");
    assert_eq!(found(&list, DENY)["state"], "off");
    let states = list["lessons"].as_array().unwrap().iter();
    assert!(states.clone().all(|l| l["state"] != "on"), "{list}");
    let file = r.data.join(SCORECARDS_FILE);
    let saved = std::fs::read_to_string(&file).unwrap();
    let now = format!("\"detectorVersion\":{DETECTOR_VERSION}");
    assert!(saved.contains(&now), "{saved}");
    std::fs::write(&file, saved.replace(&now, "\"detectorVersion\":1")).unwrap();
    r.checks = r.linked(builder, Arc::new(|| false), Arc::new(GitWorktrees));
    let older = list_at(&r, &r.path()).expect("a list");
    assert_eq!(older, list, "the stacks of an older scorecard still count");
}

#[test]
fn a_ready_job_keeps_its_lesson_offered_and_named() {
    let s = set("lessons-ready", &[PIN, POLICY]);
    s.run_all();
    let args = json!({"path": s.r.path()});
    let list = s
        .ops
        .call(&agent_caller(), ops::CHECKS_LESSONS_LIST, &args)
        .expect("a list");
    let ready = found(&list, PIN);
    assert_eq!(
        (&ready["state"], &ready["job"]),
        (&json!("offered"), &json!("filled"))
    );
}

#[test]
fn a_start_that_waited_and_was_dropped_says_why_it_will_not_run() {
    let s = set("lessons-dropped", &[PIN, POLICY]);
    let [failed, ready] = [&s.order[0], &s.order[1]];
    s.plan_fails(failed);
    s.plan_does_all(ready);
    s.run_all();
    s.plan_works();
    let spec = job(failed).unwrap();
    let behind = (s.id.as_str(), None);
    let refused = s.ops.wait_behind(&s.r.path(), spec, None, behind);
    let refused = refused.expect_err("the job no longer waits");
    let item = item_title(&spec.item).unwrap();
    assert_eq!(refused.message, t::settings::checks_upgrades_in_setup(item));
    assert!(waiting(&s.r).is_empty());
    assert_eq!(row(&s.r, failed).state, JobState::Failed);
}
