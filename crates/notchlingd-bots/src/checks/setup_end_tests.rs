use super::setup_parts_review_tests::{rust_files, FakeBuilder, Gate, Rig};
use super::setup_queue_tests::{allow, git, part, real_rig, rig_of};
use super::ChecksAsks;
use crate::checks_mistakes_build::{GitWorktrees, Worktrees};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::consent::{Consent, CHECKS_SETUP};
use notchling_engine::inbox::{ActionId, Item, State};
use notchling_local_api::ops;
use notchling_work::checks::upgrades::job;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const POLICY: &str = "rust.cargo-deny";
const PREFIX: &str = "checks-setup:";
const WITHIN: Duration = Duration::from_secs(15);

#[path = "setup_end_late_tests.rs"]
mod late;

struct Split {
    started: Sender<String>,
    go: Mutex<Receiver<()>>,
}

fn word_after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let at = args.iter().position(|a| a == flag).unwrap();
    &args[at + 1]
}

impl DelegateRunner for Split {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let label = word_after(args, "--reason").to_string();
        let folder = PathBuf::from(word_after(args, "--folder"));
        self.started.send(label.clone()).unwrap();
        self.go.lock().unwrap().recv_timeout(WITHIN).unwrap();
        if !label.ends_with(POLICY) {
            return (1, String::new(), "boom\n".to_string());
        }
        std::fs::write(folder.join("deny.toml"), "[bans]\n").unwrap();
        git(&folder, &["add", "deny.toml"]);
        git(&folder, &["commit", "-q", "-m", "deny"]);
        (0, String::new(), "done\n".to_string())
    }
}

fn lose_objects(project: &Path) {
    let objects = project.join(".git/objects");
    std::fs::rename(&objects, project.join(".git/away")).unwrap();
    std::fs::create_dir(&objects).unwrap();
}

fn find_objects(project: &Path) {
    let objects = project.join(".git/objects");
    std::fs::remove_dir_all(&objects).unwrap();
    std::fs::rename(project.join(".git/away"), &objects).unwrap();
}

struct Unreadable {
    project: PathBuf,
}

impl DelegateRunner for Unreadable {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let folder = PathBuf::from(word_after(args, "--folder"));
        std::fs::write(folder.join("deny.toml"), "[bans]\n").unwrap();
        git(&folder, &["add", "deny.toml"]);
        git(&folder, &["commit", "-q", "-m", "deny"]);
        lose_objects(&self.project);
        (0, String::new(), "done\n".to_string())
    }
}

fn relink(r: &mut Rig, runner: Arc<dyn DelegateRunner>, trees: Arc<dyn Worktrees>) {
    let acting = r.acting.clone();
    r.checks = r.linked(
        runner,
        Arc::new(move || acting.load(Ordering::SeqCst)),
        trees,
    );
    r.asks = ChecksAsks::new(r.consent.clone(), r.checks.clone());
}

fn inbox(ops: &ChecksOps) -> &Arc<InboxOps> {
    ops.gate.inbox.get().unwrap()
}

fn restart(r: &mut Rig, builder: Arc<FakeBuilder>) {
    inbox(&r.checks).flush();
    r.checks = r.restarted(builder, r.acting.load(Ordering::SeqCst));
    r.asks = ChecksAsks::new(r.consent.clone(), r.checks.clone());
    assert_eq!(inbox(&r.checks).load(), None);
}

fn notices(r: &Rig) -> Vec<Item> {
    inbox(&r.checks)
        .items()
        .into_iter()
        .filter(|i| i.id.starts_with(PREFIX))
        .collect()
}

fn the_notice(r: &Rig) -> Item {
    let mut found = notices(r);
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

fn list(r: &Rig, args: Value) -> Value {
    r.checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect("list")
}

fn setups(r: &Rig) -> Value {
    list(r, json!({"path": r.path()}))["setups"].clone()
}

fn wait(ops: &ChecksOps) {
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(WITHIN), "builder timed out");
}

fn press(r: &Rig) -> Value {
    r.asks
        .call(
            &app_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": r.path(), "ask": true, "reason": "Settings > Checks"}),
        )
        .expect("set up")
}

fn setup_cards(r: &Rig) -> Vec<Consent> {
    let target = format!("{}#setup", r.path());
    r.consent
        .store()
        .open_rows()
        .unwrap()
        .into_iter()
        .filter(|row| row.target == target && row.state.open())
        .collect()
}

fn part_ids(card: &Consent) -> Vec<String> {
    card.parts
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p["id"].as_str().map(str::to_string))
        .collect()
}

fn ticked_jobs(card: &Consent) -> usize {
    card.parts
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p["kind"] == "job" && p["ticked"] == true)
        .count()
}

#[test]
fn set_up_in_settings_opens_the_ticked_card_and_a_second_press_returns_it() {
    let r = rig_of("app-press", &FakeBuilder::new(0, Gate::open()), false);
    let first = press(&r);
    assert_eq!(first["request"]["kind"], CHECKS_SETUP, "{first}");
    let cards = setup_cards(&r);
    assert_eq!(cards.len(), 1);
    assert!(part_ids(&cards[0]).contains(&"checks".to_string()));
    assert!(ticked_jobs(&cards[0]) > 0, "{:?}", cards[0].parts);
    let again = press(&r);
    assert_eq!(again["request"]["id"], first["request"]["id"]);
    assert_eq!(setup_cards(&r).len(), 1);
}

#[test]
fn set_up_on_the_inbox_offer_opens_the_same_ticked_card() {
    let r = rig_of("offer-press", &FakeBuilder::new(0, Gate::open()), false);
    let offered = r.asks.offer_tick(std::slice::from_ref(&r.project));
    assert_eq!(offered.len(), 1);
    inbox(&r.checks)
        .decide(&offered[0], ActionId::Choice1, "mac")
        .expect("set up");
    let cards = setup_cards(&r);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].kind, CHECKS_SETUP);
    assert!(ticked_jobs(&cards[0]) > 0, "{:?}", cards[0].parts);
    assert_eq!(press(&r)["request"]["id"], cards[0].id.as_str());
    assert_eq!(setup_cards(&r).len(), 1);
}

#[test]
fn set_up_still_offers_the_checks_when_git_cannot_be_read() {
    let r = real_rig("end-unread", &[], &FakeBuilder::new(0, Gate::open()), false);
    lose_objects(&r.project);
    press(&r);
    let cards = setup_cards(&r);
    assert_eq!(cards.len(), 1);
    assert_eq!(part_ids(&cards[0]), ["checks"]);
}

#[test]
fn two_jobs_with_one_failing_give_one_notice_after_the_second() {
    let mut r = real_rig("end-split", &[], &FakeBuilder::new(0, Gate::open()), true);
    let (started, starts) = channel();
    let (go, gate) = channel();
    let runner = Arc::new(Split {
        started,
        go: Mutex::new(gate),
    });
    relink(&mut r, runner, Arc::new(GitWorktrees));
    let (id, _) = allow(&r, &[POLICY, FMT]);

    let first = starts.recv_timeout(WITHIN).unwrap();
    assert!(notices(&r).is_empty());
    let jobs = notchling_work::checks::upgrades::Jobs::new(&r.data);
    let claimed: Vec<_> = jobs.rows(None).into_iter().map(|row| row.setup).collect();
    assert_eq!(claimed, [Some(id.clone())], "claimed while it runs");
    go.send(()).unwrap();
    let second = starts.recv_timeout(WITHIN).unwrap();
    assert_ne!(first, second);
    assert!(notices(&r).is_empty(), "between jobs");
    let midway = setups(&r);
    assert_eq!(midway[0]["ended"], false, "{midway}");
    let running = midway[0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|j| j["state"] == "running")
        .count();
    assert_eq!(running, 1, "{midway}");
    go.send(()).unwrap();
    wait(&r.checks);

    let notice = the_notice(&r);
    assert_eq!(notice.id, format!("{PREFIX}{id}"));
    assert_eq!(
        notice.title,
        "project: setup is finished. 1 of 2 jobs are ready."
    );
    assert!(
        notice.detail.contains("agent/checks-rust-cargo-deny"),
        "{}",
        notice.detail
    );
    assert!(notice.detail.contains("boom"), "{}", notice.detail);
    assert!(
        notice.detail.contains("Settings > Checks"),
        "{}",
        notice.detail
    );
    assert_eq!(notice.actions.len(), 1);
    assert_eq!(notice.actions[0].id, ActionId::Done);
    assert!(!notice.needs_user(), "one job is ready");
    assert_eq!(notice.needs_you, Some(false), "older versions read this");

    assert_eq!(
        setups(&r),
        json!([{
            "consentId": id,
            "project": r.path(),
            "ended": true,
            "branch": "agent/checks-rust-cargo-deny",
            "jobs": [
                {"job": FMT, "state": "failed", "branch": "agent/checks-rust-rustfmt", "error": "boom"},
                {"job": POLICY, "state": "filled", "branch": "agent/checks-rust-cargo-deny"},
            ],
        }])
    );
}

#[test]
fn a_setup_whose_jobs_all_fail_counts_in_the_inbox() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("end-all-fail", &builder, true);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    assert!(notices(&r).is_empty());
    builder.gate.release();
    r.wait_builder();
    let notice = the_notice(&r);
    assert_eq!(
        notice.title,
        "project: setup is finished. 0 of 2 jobs are ready."
    );
    assert!(notice.needs_user());
    assert_eq!(
        notice
            .detail
            .matches("The builder changed nothing.")
            .count(),
        2,
        "{}",
        notice.detail
    );
}

#[test]
fn a_restart_between_jobs_gives_one_notice_and_a_dismissed_one_stays_gone() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let mut r = rig_of("end-restart", &builder, true);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    r.acting.store(false, Ordering::SeqCst);
    builder.gate.release();
    r.wait_builder();
    assert!(notices(&r).is_empty(), "one job still waits");

    r.acting.store(true, Ordering::SeqCst);
    restart(&mut r, FakeBuilder::new(0, Gate::open()));
    r.checks.resume_setup_queues();
    r.wait_builder();
    let notice = the_notice(&r);
    inbox(&r.checks)
        .decide(&notice.id, ActionId::Done, "mac")
        .expect("done");

    restart(&mut r, FakeBuilder::new(0, Gate::open()));
    r.checks.resume_setup_queues();
    r.checks.sweep_upgrades();
    assert_ne!(the_notice(&r).state, State::Open);
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("again by hand");
    r.wait_builder();
    assert_ne!(the_notice(&r).state, State::Open);
}

#[test]
fn a_job_the_restart_stopped_still_ends_the_setup() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let mut r = rig_of("end-stopped", &builder, true);
    allow(&r, &[FMT]);
    builder.gate.wait_entered(1);
    let before = r.checks.clone();
    restart(&mut r, FakeBuilder::new(0, Gate::open()));
    r.checks.resume_setup_queues();
    let notice = the_notice(&r);
    assert!(
        notice.detail.contains("the daemon restarted while it ran"),
        "{}",
        notice.detail
    );
    assert!(notice.needs_user());
    builder.gate.release();
    wait(&before);
}

#[test]
fn an_unread_commit_delays_the_notice() {
    let mut r = real_rig(
        "end-unread-commit",
        &[],
        &FakeBuilder::new(0, Gate::open()),
        true,
    );
    let runner = Arc::new(Unreadable {
        project: r.project.clone(),
    });
    relink(&mut r, runner, Arc::new(GitWorktrees));
    allow(&r, &[POLICY]);
    wait(&r.checks);
    assert!(notices(&r).is_empty());
    let held = list(&r, json!({}))["setups"].clone();
    assert_eq!(held[0]["ended"], false, "{held}");
    let error = held[0]["jobs"][0]["error"].as_str().unwrap_or_default();
    assert!(error.contains("couldn't be read"), "{held}");

    find_objects(&r.project);
    r.checks.sweep_upgrades();
    let notice = the_notice(&r);
    assert_eq!(
        notice.title,
        "project: setup is finished. 1 of 1 job is ready."
    );
    assert!(!notice.needs_user());
    assert_eq!(setups(&r)[0]["ended"], true);
}

#[test]
fn another_projects_jobs_never_appear_in_a_setup() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("end-two", &builder, true);
    let other = r.project.parent().unwrap().join("other");
    for (rel, content) in rust_files() {
        let path = other.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let other = other.display().to_string();
    let reply = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": other, "parts": [part(DENY)], "consent": {"reason": "set up"}}),
        )
        .expect("request");
    let theirs = reply["request"]["id"].as_str().unwrap().to_string();
    r.allow_parts(&theirs, json!([part(DENY)])).expect("apply");
    builder.gate.release();
    r.wait_builder();
    builder.gate.hold();
    let (mine, _) = allow(&r, &[FMT]);
    builder.gate.release();
    r.wait_builder();

    let found = notices(&r);
    assert_eq!(found.len(), 2, "{found:?}");
    let mine_notice = found
        .iter()
        .find(|i| i.id == format!("{PREFIX}{mine}"))
        .unwrap();
    assert!(mine_notice.title.starts_with("project: "));
    assert!(mine_notice.title.ends_with("0 of 1 job is ready."));
    assert_eq!(
        mine_notice.detail.lines().count(),
        2,
        "{}",
        mine_notice.detail
    );
    let listed = setups(&r);
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed[0]["consentId"], mine.as_str());
    assert_eq!(listed[0]["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["jobs"][0]["job"], FMT);
    let all = list(&r, json!({}))["setups"].clone();
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
}

#[test]
fn there_is_no_notice_when_no_job_ever_ran() {
    let r = rig_of("end-never", &FakeBuilder::new(0, Gate::open()), false);
    allow(&r, &[FMT]);
    std::fs::remove_file(r.project.join("Cargo.toml")).unwrap();
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert!(notices(&r).is_empty());
    let listed = setups(&r);
    assert_eq!(listed[0]["ended"], true, "{listed}");
    assert_eq!(
        listed[0]["jobs"],
        json!([{"job": FMT, "state": "failed", "error": "that job no longer fits the project"}])
    );
}

#[test]
fn declining_the_last_waiting_job_ends_the_setup() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("end-decline", &builder, true);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    r.acting.store(false, Ordering::SeqCst);
    builder.gate.release();
    r.wait_builder();
    assert!(notices(&r).is_empty());
    r.checks
        .decline_job(&r.path(), job(DENY).unwrap())
        .expect("not now");
    let notice = the_notice(&r);
    assert!(notice.detail.contains("Not now"), "{}", notice.detail);
}

#[test]
fn a_waiting_job_you_start_by_hand_still_ends_the_setup() {
    let r = rig_of("end-by-hand", &FakeBuilder::new(0, Gate::open()), false);
    allow(&r, &[FMT]);
    assert_eq!(setups(&r)[0]["ended"], false);
    assert_eq!(setups(&r)[0]["jobs"][0]["state"], "waiting");
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("by hand");
    r.wait_builder();
    the_notice(&r);
}

#[test]
fn a_job_left_waiting_on_its_own_card_makes_the_notice_count() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("end-asked", &builder, true);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    r.acting.store(false, Ordering::SeqCst);
    builder.gate.release();
    r.wait_builder();
    r.checks
        .call(
            &agent_caller(),
            ops::CHECKS_UPGRADES_START,
            &json!({"path": r.path(), "job": FMT}),
        )
        .expect("its own card");
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    let notice = the_notice(&r);
    assert!(notice.needs_user(), "{}", notice.detail);
}
