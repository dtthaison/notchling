use super::setup_parts_review_tests::{FakeBuilder, FakeTrees, Gate, Rig};
use super::setup_queue::{QueueState, QueuedJob, SetupQueue, FILE};
use super::setup_queue_tests::{allow, git, part, real_rig, rig_of, row};
use crate::checks_mistakes_build::{AddError, GitWorktrees, Pick, Picker, Worktrees, WORKTREES};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::BRIEFS;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError};
use notchling_work::checks::files::Files;
use notchling_work::checks::upgrades::{self, branch_for, job, JobState, Jobs};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const HOUR_MS: i64 = 3_600_000;

fn waiting(r: &Rig) -> Vec<QueuedJob> {
    SetupQueue::new(&r.data).waiting(None).unwrap()
}

fn wait(ops: &ChecksOps) {
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(Duration::from_secs(90)), "builder timed out");
}

fn listed(r: &Rig) -> Value {
    let args = json!({"path": r.path()});
    r.checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect("a list")
}

fn still_waits(r: &Rig, jobs: &[&str], why: &str) {
    let kept = waiting(r);
    let ids: Vec<&str> = kept.iter().map(|w| w.job.as_str()).collect();
    assert_eq!(ids, jobs, "a yes was dropped");
    assert!(kept.iter().all(|w| w.state == QueueState::Pending));
    assert!(Jobs::new(&r.data).read(None).unwrap().is_empty());
    let list = listed(r);
    let (tried, others) = kept.split_last().unwrap();
    let said = tried.error.as_deref().unwrap_or_default();
    assert!(said.contains(why), "{list}");
    assert!(others.iter().all(|w| w.error.is_none()), "{list}");
    let text = crate::checks_upgrades_cli::text_for(&list);
    assert!(text.contains(&format!("{}  waiting  {said}", tried.job)));
}

#[test]
fn a_worktree_that_was_not_added_drops_no_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("add-failed", &[], &builder, false);
    allow(&r, &[FMT, DENY]);
    r.acting.store(true, Ordering::SeqCst);
    let name = format!(".git/refs/heads/{}.lock", branch_for(FMT));
    let lock = r.project.join(name);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();
    r.checks.sweep_upgrades();
    assert!(builder.jobs().is_empty());
    still_waits(&r, &[DENY, FMT], "git worktree add");

    std::fs::remove_file(&lock).unwrap();
    r.checks.sweep_upgrades();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 2);
    assert!(waiting(&r).is_empty());
}

struct Pool {
    empty: AtomicBool,
    off: bool,
}

impl Picker for Pool {
    fn picks(&self, _role: &str) -> Vec<Pick> {
        if self.empty.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let words = ["codex", "gpt-6.2-sol", "high"].map(str::to_string);
        vec![words.into()]
    }

    fn turned_off(&self) -> bool {
        self.off
    }
}

fn with_pool(r: &Rig, builder: &Arc<FakeBuilder>, off: bool) -> (Arc<ChecksOps>, Arc<Pool>) {
    let pool = Arc::new(Pool {
        empty: AtomicBool::new(true),
        off,
    });
    let clock = r.clock.clone();
    let ops = r.linked_by(
        Arc::new(move || clock.load(Ordering::SeqCst)),
        builder.clone(),
        Arc::new(|| true),
        r.trees.clone(),
        pool.clone(),
    );
    (ops, pool)
}

#[test]
fn accounts_without_room_drop_no_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("no-room", &builder, false);
    allow(&r, &[FMT, DENY]);
    let (ops, pool) = with_pool(&r, &builder, false);
    ops.sweep_upgrades();
    assert!(r.trees.added.lock().unwrap().is_empty());
    still_waits(&r, &[DENY, FMT], "no pick");

    pool.empty.store(false, Ordering::SeqCst);
    ops.sweep_upgrades();
    wait(&ops);
    assert_eq!(builder.jobs().len(), 2);
    assert!(waiting(&r).is_empty());
}

#[test]
fn tools_that_are_turned_off_end_a_job_with_the_reason() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("tools-off", &builder, false);
    allow(&r, &[FMT, DENY]);
    let (ops, _) = with_pool(&r, &builder, true);
    ops.sweep_upgrades();
    assert!(waiting(&r).is_empty());
    for id in [FMT, DENY] {
        let ended = row(&r, id);
        assert_eq!(ended.state, JobState::Failed);
        assert!(ended.error.unwrap().contains("no pick"));
    }
}

#[test]
fn a_clone_without_a_base_commit_ends_a_job_with_the_reason() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("no-base-start", &[], &builder, false);
    let head = "refs/remotes/origin/HEAD";
    git(&r.project, &["symbolic-ref", "-d", head]);
    let reply = r.request(json!({"withParts": true})).expect("a card");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let parts = reply["request"]["parts"].as_array().unwrap();
    let mut ids = parts.iter().filter_map(|p| p["id"].as_str());
    let first = ids.find(|id| id.starts_with("job:")).unwrap();
    r.allow_parts(&id, json!([first])).expect("apply");
    r.acting.store(true, Ordering::SeqCst);
    r.checks.sweep_upgrades();
    assert!(waiting(&r).is_empty(), "waits for a base that never comes");
    let ended = row(&r, first.strip_prefix("job:").unwrap());
    assert_eq!(ended.state, JobState::Failed);
    let error = ended.error.unwrap();
    assert!(error.contains("from origin/HEAD failed"), "{error}");
}

struct Stuck {
    stuck: AtomicBool,
    adds: AtomicUsize,
}

impl Worktrees for Stuck {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        self.adds.fetch_add(1, Ordering::SeqCst);
        GitWorktrees.add(project, branch, folder, base)?;
        if !self.stuck.load(Ordering::SeqCst) {
            return Ok(());
        }
        let at = folder.display().to_string();
        git(project, &["worktree", "lock", &at]);
        Err(AddError {
            why: "git took longer than 120 s".to_string(),
            left: true,
            no_base: false,
        })
    }

    fn undo_add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        match self.stuck.load(Ordering::SeqCst) {
            true => Err("git took longer than 120 s".to_string()),
            false => GitWorktrees.undo_add(project, branch, folder),
        }
    }

    fn head(&self, folder: &Path) -> Option<String> {
        GitWorktrees.head(folder)
    }

    fn changed(&self, folder: &Path) -> Result<bool, String> {
        GitWorktrees.changed(folder)
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        GitWorktrees.tree(repo, rev)
    }

    fn branch_exists(&self, project: &Path, branch: &str) -> bool {
        GitWorktrees.branch_exists(project, branch)
    }
}

#[test]
fn what_a_failed_add_left_goes_before_the_next_try() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("leftover", &[], &builder, false);
    allow(&r, &[FMT]);
    let trees = Arc::new(Stuck {
        stuck: AtomicBool::new(true),
        adds: AtomicUsize::new(0),
    });
    let ops = r.linked(builder.clone(), Arc::new(|| true), trees.clone());
    let folders = || std::fs::read_dir(r.data.join(WORKTREES)).unwrap().count();
    for _ in 0..3 {
        ops.sweep_upgrades();
        r.clock.fetch_add(HOUR_MS, Ordering::SeqCst);
        assert_eq!(folders(), 1);
        still_waits(&r, &[FMT], "git took longer than 120 s");
    }
    assert_eq!(trees.adds.load(Ordering::SeqCst), 1);

    trees.stuck.store(false, Ordering::SeqCst);
    ops.sweep_upgrades();
    wait(&ops);
    assert_eq!(builder.jobs().len(), 1);
    assert_eq!(folders(), 1);
    assert_eq!(row(&r, FMT).builder.unwrap().branch, branch_for(FMT));
}

#[test]
fn a_full_disk_when_a_job_starts_drops_no_yes() {
    for blocked in [format!("{}.tmp", upgrades::FILE), BRIEFS.to_string()] {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of("full-start", &builder, false);
        allow(&r, &[FMT, DENY]);
        r.acting.store(true, Ordering::SeqCst);
        let full = r.data.join(&blocked);
        let brief = blocked == BRIEFS;
        match brief {
            true => std::fs::write(&full, "").unwrap(),
            false => std::fs::create_dir(&full).unwrap(),
        }
        r.checks.sweep_upgrades();
        r.wait_builder();
        assert!(builder.jobs().is_empty(), "{blocked}");
        still_waits(&r, &[DENY, FMT], "os error");
        assert!(r.trees.branches.lock().unwrap().is_empty(), "{blocked}");

        match brief {
            true => std::fs::remove_file(&full).unwrap(),
            false => std::fs::remove_dir(&full).unwrap(),
        }
        r.checks.sweep_upgrades();
        r.wait_builder();
        assert_eq!(builder.jobs().len(), 2, "{blocked}");
    }
}

fn not_now(ops: &ChecksOps, r: &Rig, id: &str) -> Result<Value, ApiError> {
    let args = json!({"path": r.path(), "job": id, "answer": "not_now"});
    ops.call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args)
}

struct PutOffLate {
    trees: Arc<FakeTrees>,
    data: PathBuf,
    path: String,
}

impl Worktrees for PutOffLate {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        self.trees.add(project, branch, folder, base)
    }

    fn head(&self, folder: &Path) -> Option<String> {
        std::fs::write(self.data.join(FILE), "[{").unwrap();
        let store = Jobs::new(&self.data);
        store.decline(&self.path, job(FMT).unwrap(), 1).unwrap();
        self.trees.head(folder)
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        self.trees.tree(repo, rev)
    }

    fn remove(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.trees.remove(project, branch, folder)
    }
}

#[test]
fn not_now_wins_when_the_queue_no_longer_tells() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("late-not-now", &builder, false);
    allow(&r, &[FMT]);
    let trees = Arc::new(PutOffLate {
        trees: r.trees.clone(),
        data: r.data.clone(),
        path: r.path(),
    });
    let ops = r.linked(builder.clone(), Arc::new(|| true), trees);
    ops.sweep_upgrades();
    wait(&ops);
    assert!(builder.jobs().is_empty(), "started after Not Now");
    assert_eq!(row(&r, FMT).state, JobState::Declined);
    assert_eq!(r.trees.removed.lock().unwrap().clone(), [branch_for(FMT)]);
}

#[test]
fn not_now_that_cannot_leave_the_queue_puts_nothing_off() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("stuck-not-now", &builder, false);
    allow(&r, &[FMT]);
    let full = r.data.join(FILE).with_extension("json.tmp");
    std::fs::create_dir(&full).unwrap();
    not_now(&r.checks, &r, FMT).expect_err("the queue can't be written");
    assert!(Jobs::new(&r.data).get(&r.path(), FMT).is_none());
    std::fs::remove_dir(&full).unwrap();
    not_now(&r.checks, &r, FMT).expect("not now");
    assert_eq!(row(&r, FMT).state, JobState::Declined);
    assert!(waiting(&r).is_empty());
}

struct Pruner {
    project: PathBuf,
}

impl DelegateRunner for Pruner {
    fn run(&self, _args: &[String]) -> (i32, String, String) {
        std::fs::remove_dir_all(self.project.join(".git/worktrees")).unwrap();
        (0, String::new(), "done\n".to_string())
    }
}

#[test]
fn a_commit_unread_for_a_day_ends_its_job() {
    let r = real_rig("day", &[], &FakeBuilder::new(0, Gate::open()), true);
    let runner = Arc::new(Pruner {
        project: r.project.clone(),
    });
    let ops = r.linked(runner, Arc::new(|| true), Arc::new(GitWorktrees));
    let spec = job(FMT).unwrap();
    ops.start_job(&r.path(), spec, None).expect("start");
    wait(&ops);
    r.clock.fetch_add(24 * HOUR_MS - 1, Ordering::SeqCst);
    ops.sweep_upgrades();
    assert!(row(&r, FMT).to_judge());
    r.request(json!({"parts": [part(FMT)]}))
        .expect_err("still judged");

    r.clock.fetch_add(1, Ordering::SeqCst);
    ops.sweep_upgrades();
    let ended = row(&r, FMT);
    assert_eq!(ended.state, JobState::Failed);
    assert!(!ended.to_judge());
    let error = ended.builder.unwrap().error.unwrap();
    assert!(error.contains("for 24 hours"), "{error}");
    assert!(!error.contains("10 minutes"), "{error}");
    r.request(json!({"parts": [part(FMT)]}))
        .expect("offered again");
}

#[test]
fn a_mistakes_sweep_that_panicked_does_not_stop_the_jobs() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("panic-sweep", &builder, false);
    allow(&r, &[FMT]);
    let panics = Arc::new(AtomicBool::new(false));
    let armed = panics.clone();
    let ops = r.linked_by(
        Arc::new(move || {
            assert!(!armed.swap(false, Ordering::SeqCst), "the sweep broke");
            1_000_000
        }),
        builder.clone(),
        Arc::new(|| true),
        r.trees.clone(),
        Arc::new(super::setup_parts_review_tests::Pool),
    );
    panics.store(true, Ordering::SeqCst);
    ops.sweep_all();
    assert!(!panics.load(Ordering::SeqCst), "nothing panicked");
    wait(&ops);
    assert_eq!(builder.jobs().len(), 1);
}
