use super::setup_commit_tests::editor;
use super::setup_noted::Busy;
use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_queue_tests::{git, part, real_rig, row};
use super::ChecksAsks;
use crate::checks_mistakes_build::GitWorktrees;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::consent::State as ConsentState;
use notchling_local_api::{ops, ApiError, ErrorCode};
use notchling_work::checks::config::CONFIG_PATH;
use notchling_work::checks::undo;
use notchling_work::checks::upgrades::{JobState, Jobs};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const FMT: &str = "rust.rustfmt";
pub(super) const LINT: &str = "rust.clippy-deny";
pub(super) const HOOKED: &str = r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"notchling hook --gate"}]}]}}"#;
pub(super) const WAIT: Duration = Duration::from_secs(15);

pub(super) struct Bench {
    pub(super) r: Rig,
    pub(super) unhook: Arc<AtomicBool>,
}

fn link(r: &Rig, passes: bool) -> Arc<AtomicBool> {
    let settings = r.home.join(".claude/settings.json");
    r.checks.link_claude_settings(settings.clone());
    let file = settings.clone();
    r.checks.link_install_hook(Arc::new(move || {
        std::fs::write(&file, HOOKED).unwrap();
        Ok(json!({"applied": true}))
    }));
    let works = Arc::new(AtomicBool::new(true));
    let may = works.clone();
    r.checks.link_remove_hook(Arc::new(move || {
        if !may.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::Failed, "settings are locked"));
        }
        std::fs::write(&settings, "{}").unwrap();
        Ok(json!({"applied": true}))
    }));
    link_runs(r, passes);
    works
}

pub(super) fn link_runs(r: &Rig, passes: bool) {
    let verdict = if passes { "pass" } else { "fail" };
    r.checks.link_setup_runner(Arc::new(move |_, set| {
        Ok(
            json!({"run": {"result": {"set": set, "verdict": verdict, "ms": 5,
            "sandboxed": true, "network": false, "steps": []}}}),
        )
    }));
    r.checks.offers.set_temp_roots(Vec::new());
}

pub(super) fn bare(tag: &str, runner: Arc<dyn DelegateRunner>, acting: bool) -> Rig {
    let mut r = real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false);
    r.checks = r.linked(runner, Arc::new(move || acting), Arc::new(GitWorktrees));
    r.asks = ChecksAsks::new(r.consent.clone(), r.checks.clone());
    r
}

pub(super) fn bench_by(
    tag: &str,
    runner: Arc<dyn DelegateRunner>,
    acting: bool,
    passes: bool,
) -> Bench {
    let r = bare(tag, runner, acting);
    let unhook = link(&r, passes);
    Bench { r, unhook }
}

pub(super) fn bench(tag: &str) -> Bench {
    bench_by(tag, FakeBuilder::new(0, Gate::open()), false, true)
}

impl Bench {
    pub(super) fn set_up(&self, parts: &[&str]) -> String {
        let reply = self.r.request(json!({ "parts": parts })).expect("request");
        let id = reply["request"]["id"].as_str().unwrap().to_string();
        let done = self.r.allow_parts(&id, json!(parts)).expect("set up");
        assert!(done["parts"].is_array(), "{done}");
        id
    }

    pub(super) fn path(&self) -> Value {
        json!({"path": self.r.path()})
    }

    pub(super) fn plan(&self) -> Value {
        let op = ops::CHECKS_SETUP_UNDO_PLAN;
        let asked = self.r.asks.call(&agent_caller(), op, &self.path());
        asked.expect("a plan")
    }

    pub(super) fn ask(&self) -> Result<String, ApiError> {
        let mut args = self.path();
        args["consent"] = json!({"reason": "not wanted"});
        let op = ops::CHECKS_SETUP_UNDO_REQUEST;
        let reply = self.r.asks.call(&agent_caller(), op, &args)?;
        assert_eq!(reply["state"], "waiting", "{reply}");
        Ok(reply["request"]["id"].as_str().unwrap().to_string())
    }

    pub(super) fn allow(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.r.consent.get_row(id).unwrap();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        crate::cited::Cited::apply(
            &*self.r.asks,
            &app_caller(),
            ops::CHECKS_SETUP_UNDO_APPLY,
            &args,
            &|_| panic!("the card itself applies"),
        )
    }

    pub(super) fn undo(&self) -> Result<Value, ApiError> {
        let id = self.ask()?;
        self.allow(&id)
    }

    pub(super) fn file(&self) -> std::path::PathBuf {
        self.r.project.join(CONFIG_PATH)
    }

    pub(super) fn hooked(&self) -> bool {
        self.r.checks.gate_slot() == Some(true)
    }

    pub(super) fn approvals(&self) -> usize {
        self.r.checks.sets.approvals_ref().unwrap().all().len()
    }

    pub(super) fn gate(&self) -> notchling_work::checks::gate::ProjectGate {
        self.r.checks.gate_settings_of(&self.r.path()).unwrap()
    }

    pub(super) fn set_gate(&self, mut args: Value) {
        args["path"] = json!(self.r.path());
        self.r.checks.gate_set(&args).expect("the user's change");
    }

    pub(super) fn untouched(&self) {
        assert!(self.file().exists(), "the file went");
        assert!(self.gate().on, "the gate went off");
        assert!(self.hooked(), "the hook went");
        assert!(self.approvals() > 0, "the approvals went");
    }

    pub(super) fn waiting(&self) -> usize {
        let queue = self.r.checks.upgrades.setup_queue.as_ref().unwrap();
        queue.waiting(None).unwrap().len()
    }

    pub(super) fn change_row(&self, job: &str, edit: impl Fn(&mut Value)) {
        let file = self.r.data.join("checks/upgrades.json");
        let mut all: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let rows: Vec<&mut Value> = match &mut all {
            Value::Array(rows) => rows.iter_mut().collect(),
            Value::Object(rows) => rows.values_mut().collect(),
            _ => panic!("no rows"),
        };
        rows.into_iter().filter(|r| r["job"] == job).for_each(edit);
        std::fs::write(&file, serde_json::to_vec(&all).unwrap()).unwrap();
    }
}

pub(super) fn parts_of(list: &Value) -> Vec<String> {
    let name = |row: &Value| {
        let words = ["part", "field", "tool", "job", "set", "state", "reason"];
        let found = words.iter().filter_map(|key| row[*key].as_str());
        found.collect::<Vec<_>>().join(" ")
    };
    list.as_array().unwrap().iter().map(name).collect()
}

pub(super) fn has(list: &Value, name: &str) -> bool {
    parts_of(list).iter().any(|p| p == name)
}

pub(super) fn reason(error: &ApiError) -> String {
    let data = error.data.clone().unwrap_or_default();
    data["reason"].as_str().unwrap_or_default().to_string()
}

fn branches(r: &Rig) -> String {
    git(
        &r.project,
        &["branch", "--list", "--format=%(refname:short)"],
    )
}

#[test]
fn a_setup_goes_back_except_the_one_gate_value_the_user_changed() {
    let b = bench("undo-whole");
    let setup = b.set_up(&["checks", &part(FMT)]);
    b.untouched();
    assert_eq!(b.waiting(), 1);
    b.set_gate(json!({"maxRetries": 5}));

    let plan = b.plan();
    assert_eq!(plan["canUndo"], true, "{plan}");
    assert_eq!(plan["setup"], setup.as_str());
    assert_eq!(parts_of(&plan["stays"]), ["gate maxRetries changed"]);
    for name in ["gate on", "hook", "file", &format!("job {FMT} waiting")] {
        assert!(has(&plan["goesBack"], name), "{name}: {plan}");
    }
    b.untouched();

    let done = b.undo().expect("undone");
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(parts_of(&done["stays"]), ["gate maxRetries changed"]);
    let text = done["stays"][0]["text"].as_str().unwrap();
    assert!(text.contains("retries"), "{text}");
    assert!(!b.r.project.join(".notchling").exists());
    assert!(!b.gate().on);
    assert_eq!(b.gate().max_retries, 5);
    assert!(!b.hooked());
    assert_eq!((b.approvals(), b.waiting()), (0, 0));
    assert_eq!(b.plan()["reason"], "nothing");
    assert_eq!(reason(&b.ask().unwrap_err()), "nothing");
}

#[test]
fn a_file_git_tracks_or_the_user_edited_stays_and_is_named() {
    for (tag, tracked) in [("undo-tracked", true), ("undo-edited", false)] {
        let b = bench(tag);
        b.set_up(&["checks"]);
        if tracked {
            git(&b.r.project, &["add", "-f", CONFIG_PATH]);
        } else {
            let text = std::fs::read_to_string(b.file()).unwrap();
            std::fs::write(b.file(), format!("{text}\n")).unwrap();
        }
        let done = b.undo().expect("undone");
        let why = if tracked { "tracked_by_git" } else { "changed" };
        assert_eq!(parts_of(&done["stays"]), [format!("file {why}")]);
        assert!(b.file().exists());
        assert!(!b.gate().on && !b.hooked());
        assert_eq!(b.approvals(), 0);
    }
}

struct Stoppable {
    begun: std::sync::mpsc::Sender<()>,
}

impl DelegateRunner for Stoppable {
    fn run(&self, _: &[String]) -> (i32, String, String) {
        panic!("a job runs so that it can be stopped")
    }

    fn run_stoppable(&self, _: &[String], stop: Arc<AtomicBool>) -> (i32, String, String) {
        self.begun.send(()).unwrap();
        let (_held, never) = channel::<()>();
        let end = Instant::now() + WAIT;
        while !stop.load(Ordering::SeqCst) {
            assert!(Instant::now() < end, "nobody stopped the job");
            let tick = never.recv_timeout(Duration::from_millis(5));
            assert_eq!(tick, Err(RecvTimeoutError::Timeout));
        }
        (1, String::new(), "stopped\n".to_string())
    }
}

#[test]
fn a_running_job_is_stopped_and_the_waiting_one_never_starts() {
    let (begun, starts) = channel();
    let b = bench_by("undo-running", Arc::new(Stoppable { begun }), true, true);
    b.set_up(&[&part(FMT), &part(LINT)]);
    starts.recv_timeout(WAIT).expect("the first job runs");
    let ran = row(&b.r, FMT).builder.expect("a builder");
    assert!(branches(&b.r).contains(&ran.branch));

    let plan = b.plan();
    let jobs = [format!("job {LINT} waiting"), format!("job {FMT} running")];
    assert_eq!(parts_of(&plan["goesBack"]), jobs, "{plan}");
    let done = b.undo().expect("undone");
    assert_eq!(done["stays"], json!([]), "{done}");
    assert_ne!(row(&b.r, FMT).state, JobState::Running);
    assert!(!branches(&b.r).contains(&ran.branch), "an empty branch");
    assert!(!Path::new(&ran.folder).exists());
    b.r.checks.pump_setup_queue(&b.r.path());
    b.r.wait_builder();
    assert_eq!(b.waiting(), 0);
    assert!(starts.try_recv().is_err(), "another job started");
    assert!(Jobs::new(&b.r.data).get(&b.r.path(), LINT).is_none());
}

#[test]
fn jobs_of_an_older_setup_go_on_once_the_undo_is_over() {
    let (begun, starts) = channel();
    let b = bench_by("undo-beside", Arc::new(Stoppable { begun }), true, true);
    b.set_up(&[&part(FMT)]);
    starts.recv_timeout(WAIT).expect("the first job runs");
    b.set_up(&[&part(LINT)]);
    let hold = b.r.checks.hold_setup(&b.r.path(), Busy::Undo);
    let hold = hold.expect("free");
    let starting = crate::checks_upgrades::card_id(&b.r.path(), FMT);
    assert!(b.r.checks.upgrades.undo.stops.stop(&starting, WAIT));
    b.r.checks.pump_setup_queue(&b.r.path());
    assert!(starts.try_recv().is_err(), "a job started during an undo");
    assert_eq!(b.waiting(), 1);
    drop(hold);
    starts.recv_timeout(WAIT).expect("the next job runs");
    let done = b.undo().expect("the newest");
    assert!(has(&done["wentBack"], &format!("job {LINT} running")));
    assert_eq!(b.plan()["reason"], "nothing");
}

#[test]
fn a_branch_with_a_commit_or_a_pull_request_stays_and_is_named() {
    for (tag, pull) in [("undo-work", None), ("undo-pull", Some(12))] {
        let runner = editor(|folder| {
            std::fs::write(folder.join("rustfmt.toml"), "max_width = 90\n").unwrap();
            git(folder, &["add", "rustfmt.toml"]);
            git(folder, &["commit", "-q", "-m", "format"]);
            0
        });
        let b = bench_by(tag, runner, true, true);
        b.set_up(&["checks", &part(FMT)]);
        b.r.wait_builder();
        let built = row(&b.r, FMT).builder.expect("a builder");
        if let Some(number) = pull {
            b.change_row(FMT, |row| row["builder"]["pull"] = json!(number));
        }
        let done = b.undo().expect("undone");
        let why = if pull.is_some() {
            "has_pull_request"
        } else {
            "has_work"
        };
        assert_eq!(parts_of(&done["stays"]), [format!("branch {FMT} {why}")]);
        assert_eq!(done["stays"][0]["branch"], built.branch.as_str());
        assert_eq!(done["stays"][0]["pull"], json!(pull));
        assert!(branches(&b.r).contains(&built.branch));
        assert!(folder_still_has_work(&built.folder));
        assert!(!b.file().exists() && !b.gate().on);
    }
}

fn folder_still_has_work(folder: &str) -> bool {
    Path::new(folder).join("rustfmt.toml").exists()
}

#[test]
fn of_two_setups_the_newest_goes_first() {
    let b = bench("undo-two");
    let first = b.set_up(&["checks"]);
    let second = b.set_up(&[&part(FMT)]);
    assert_eq!(b.plan()["setup"], second.as_str());
    let done = b.undo().expect("the newest");
    assert_eq!(parts_of(&done["wentBack"]), [format!("job {FMT} waiting")]);
    b.untouched();
    assert_eq!(b.plan()["setup"], first.as_str());
    b.undo().expect("the older");
    assert!(!b.file().exists() && !b.gate().on);
    assert_eq!(b.plan()["reason"], "nothing");
}

#[test]
fn a_setup_without_a_record_is_too_old_and_nothing_changes() {
    let b = bench("undo-old");
    b.set_up(&["checks"]);
    std::fs::remove_file(b.r.data.join(undo::FILE)).unwrap();
    let plan = b.plan();
    assert_eq!(plan["canUndo"], false);
    assert_eq!(plan["reason"], "too_old");
    assert_eq!(plan["message"], "This setup is too old to undo");
    let refused = b.ask().unwrap_err();
    assert_eq!(reason(&refused), "too_old");
    assert_eq!(refused.message, "This setup is too old to undo");
    b.untouched();
}

#[test]
fn a_part_that_fails_is_named_and_a_second_undo_finishes_it() {
    let b = bench("undo-fails");
    b.set_up(&["checks"]);
    b.unhook.store(false, Ordering::SeqCst);
    let failed = b.undo().unwrap_err();
    assert_eq!(reason(&failed), "undo_failed");
    let data = failed.data.clone().unwrap();
    assert_eq!(parts_of(&data["failed"]), ["hook"]);
    assert!(failed.message.contains("settings are locked"), "{failed:?}");
    assert!(!b.file().exists() && !b.gate().on, "the rest went back");
    assert!(b.hooked());

    b.unhook.store(true, Ordering::SeqCst);
    let plan = b.plan();
    assert_eq!(parts_of(&plan["goesBack"]), ["hook"], "{plan}");
    b.undo().expect("the rest");
    assert!(!b.hooked());
    assert_eq!(b.plan()["reason"], "nothing");
}

#[test]
fn a_change_between_the_card_and_the_answer_refuses_and_touches_nothing() {
    let b = bench("undo-changed");
    b.set_up(&["checks"]);
    let id = b.ask().unwrap();
    b.set_gate(json!({"maxRetries": 5}));
    let refused = b.allow(&id).unwrap_err();
    assert_eq!(reason(&refused), "changed");
    b.untouched();
    let row = b.r.consent.get_row(&id).unwrap();
    assert_eq!(row.state, ConsentState::Withdrawn);
    b.undo().expect("a new card fits");
    assert!(!b.file().exists());
}

#[test]
fn a_second_answer_does_nothing_twice() {
    let b = bench("undo-twice");
    b.set_up(&["checks"]);
    let args = {
        let plan = b.plan();
        json!({"path": b.r.path(), "setup": plan["setup"], "plan": plan["plan"]})
    };
    let op = ops::CHECKS_SETUP_UNDO_APPLY;
    let apply = || b.r.asks.call(&app_caller(), op, &args);
    assert_eq!(apply().expect("the app's own button")["done"], true);
    std::fs::create_dir_all(b.r.project.join(".notchling")).unwrap();
    std::fs::write(b.file(), "{}").unwrap();
    assert_eq!(reason(&apply().unwrap_err()), "changed");
    assert!(b.file().exists());
}

#[test]
fn a_setup_and_an_undo_of_one_project_never_run_together() {
    let b = bench("undo-busy");
    b.set_up(&["checks"]);
    let id = b.ask().unwrap();
    let more = b.r.request(json!({"parts": [part(FMT)]})).expect("request");
    let more = more["request"]["id"].as_str().unwrap();
    let path = b.r.path();
    {
        let _held = b.r.checks.hold_setup(&path, Busy::Setup).expect("free");
        assert_eq!(b.plan()["reason"], "busy");
        assert_eq!(reason(&b.ask().unwrap_err()), "busy");
        assert_eq!(reason(&b.allow(&id).unwrap_err()), "busy");
    }
    {
        let _held = b.r.checks.hold_setup(&path, Busy::Undo).expect("free");
        let refused = b.r.allow_parts(more, json!([part(FMT)])).unwrap_err();
        assert_eq!(reason(&refused), "busy");
    }
    b.untouched();
    b.allow(&id).expect("the card still works");
    b.r.allow_parts(more, json!([part(FMT)]))
        .expect("so does the other");
}

#[test]
fn an_undo_that_died_halfway_is_finished_by_the_next_one() {
    let b = bench("undo-died");
    b.set_up(&["checks", &part(FMT)]);
    let queue = b.r.checks.upgrades.setup_queue.as_ref().unwrap();
    queue.take(&b.r.path(), FMT).unwrap().expect("it waited");
    std::fs::remove_file(b.file()).unwrap();
    let plan = b.plan();
    for gone in ["file", &format!("job {FMT} waiting")] {
        assert!(!has(&plan["goesBack"], gone), "{gone}: {plan}");
    }
    assert!(has(&plan["goesBack"], "gate on"), "{plan}");
    b.undo().expect("the rest");
    assert!(!b.gate().on && !b.hooked());
    assert_eq!(b.approvals(), 0);
}

#[test]
fn a_setup_asked_on_the_older_card_is_noted_and_goes_back_too() {
    let b = bench("undo-older-card");
    let reply = b.r.request(json!({})).expect("request");
    let id = reply["request"]["id"].as_str().unwrap();
    let card = b.r.consent.get_row(id).unwrap();
    assert_eq!(card.change["action"], "setup");
    let mut args = card.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    crate::cited::Cited::apply(
        &*b.r.asks,
        &app_caller(),
        ops::CHECKS_SETUP_APPLY,
        &args,
        &|_| panic!("the card itself applies"),
    )
    .expect("set up");
    b.untouched();
    assert_eq!(b.plan()["setup"], id);
    b.undo().expect("undone");
    assert!(!b.file().exists() && !b.gate().on && !b.hooked());
    assert_eq!(b.approvals(), 0);
}

#[test]
fn the_hook_stays_while_another_project_gates_through_it() {
    let b = bench("undo-shared-hook");
    b.set_up(&["checks"]);
    let settings = b.r.checks.gate.settings().unwrap();
    settings.put("another", b.gate()).unwrap();
    let done = b.undo().expect("undone");
    assert_eq!(parts_of(&done["stays"]), ["hook needed"]);
    assert!(b.hooked());
    assert!(settings.get("another").on && !b.gate().on);
}

#[test]
fn a_gate_that_waits_for_its_checks_is_called_off() {
    let b = bench_by(
        "undo-pending",
        FakeBuilder::new(0, Gate::open()),
        false,
        false,
    );
    b.set_up(&["checks"]);
    assert!(!b.gate().on);
    assert!(b.r.checks.pending_setup(&b.r.project).is_some());
    let plan = b.plan();
    assert!(has(&plan["goesBack"], "gate on"), "{plan}");
    b.undo().expect("undone");
    assert!(b.r.checks.pending_sets(&b.r.path()).is_none());
    assert!(!b.file().exists());
}

#[test]
fn a_plan_the_card_cannot_show_whole_is_never_asked() {
    for branch in ["agent/\u{200B}checks".to_string(), "b".repeat(500)] {
        let b = bench("undo-unshown");
        let setup = b.set_up(&["checks"]);
        let records = b.r.checks.upgrades.undo.records.as_ref().unwrap();
        let place = undo::Left {
            job: FMT.to_string(),
            branch,
            folder: b.r.home.display().to_string(),
        };
        records.change(&setup, |r| r.places.push(place)).unwrap();
        assert_eq!(b.plan()["canUndo"], true);
        assert_eq!(reason(&b.ask().unwrap_err()), "unshown");
        b.untouched();
    }
}

#[test]
fn a_linked_worktree_undoes_the_setup_of_its_main_folder() {
    let b = bench("undo-linked");
    b.set_up(&["checks"]);
    let side = b.r.home.join("side");
    let at = side.display().to_string();
    git(&b.r.project, &["worktree", "add", "-q", "-b", "side", &at]);
    let deep = side.join("src");
    std::fs::create_dir_all(&deep).unwrap();
    for path in [at, deep.display().to_string()] {
        let op = ops::CHECKS_SETUP_UNDO_PLAN;
        let plan = b.r.asks.call(&agent_caller(), op, &json!({"path": path}));
        let plan = plan.expect("a plan");
        assert_eq!(plan["project"], b.r.path().as_str(), "{path}");
        assert_eq!(plan["canUndo"], true);
    }
}
