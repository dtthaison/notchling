use super::setup_parts_review_tests::{part_of, FakeBuilder, FakeTrees, Gate, Rig};
use super::setup_queue::{QueueState, QueuedJob, SetupQueue, FILE};
use super::setup_queue_tests::{allow, git, mark_started, part, real_rig, rig_of, row};
use crate::checks_mistakes_build::{AddError, GitWorktrees, Worktrees};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_local_api::ops;
use notchling_work::checks::files::Files;
use notchling_work::checks::ledger::BuildState;
use notchling_work::checks::upgrades::{self, branch_for, job, JobState, Jobs};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const POLICY: &str = "rust.cargo-deny";
const NOTE: &str = "consent-checks-setup-jobs-note";
const UNREAD: &str = "consent-checks-setup-jobs-unread";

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

fn waiting(r: &Rig) -> Vec<QueuedJob> {
    SetupQueue::new(&r.data).waiting(None).unwrap()
}

fn wait(ops: &ChecksOps) {
    let launcher = ops.mistakes.launcher.as_ref().unwrap();
    assert!(launcher.wait(Duration::from_secs(15)), "builder timed out");
}

fn card(r: &Rig, args: Value) -> (Vec<String>, Vec<String>, Value) {
    let reply = r.request(args).expect("a card");
    let id = reply["request"]["id"].as_str().unwrap();
    let row = r.consent.get_row(id).unwrap();
    let all = |list: &Value, key: &str| -> Vec<String> {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v[key].as_str().map(str::to_string))
            .collect()
    };
    let parts = row.parts.clone().unwrap_or_default();
    (all(&parts, "id"), all(&row.facts, "line"), reply)
}

#[test]
fn a_failed_listing_keeps_a_waiting_job_for_the_sweep() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("listing", &[], &builder, false);
    allow(&r, &[FMT]);
    r.acting.store(true, Ordering::SeqCst);
    lose_objects(&r.project);
    r.checks.resume_setup_queues();
    r.checks.sweep_upgrades();
    assert!(builder.jobs().is_empty());
    assert!(Jobs::new(&r.data).get(&r.path(), FMT).is_none());
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1, "the yes was dropped");
    assert_eq!(kept[0].state, QueueState::Pending);
    assert!(kept[0].error.is_some());

    find_objects(&r.project);
    r.acting.store(false, Ordering::SeqCst);
    r.checks.sweep_upgrades();
    assert!(builder.jobs().is_empty(), "started while Sessions is off");
    r.acting.store(true, Ordering::SeqCst);
    r.checks.sweep_upgrades();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
    assert!(waiting(&r).is_empty());
}

#[test]
fn a_card_offers_the_checks_when_the_files_cannot_be_read() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("card", &[], &builder, true);
    lose_objects(&r.project);
    for args in [json!({"noJobs": true}), json!({"parts": ["checks"]})] {
        let (parts, lines, _) = card(&r, args.clone());
        assert_eq!(parts, ["checks"], "{args}");
        assert!(!lines.iter().any(|l| l == UNREAD), "{args}: {lines:?}");
    }
    let (parts, lines, reply) = card(&r, json!({"withParts": true}));
    assert_eq!(parts, ["checks"]);
    assert_eq!(lines.iter().filter(|l| *l == UNREAD).count(), 1);
    assert!(!lines.iter().any(|l| l == NOTE), "{lines:?}");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    if !notchling_work::checks::runner::sandbox_available() {
        return;
    }
    let applied = r.allow_parts(&id, json!(["checks"])).expect("apply");
    let checks = part_of(&applied["parts"], "checks");
    assert_eq!(checks["state"], "done", "{checks}");

    for args in [json!({"withParts": true}), json!({"parts": [part(FMT)]})] {
        let err = r.request(args.clone()).expect_err("nothing to offer");
        assert!(
            err.message.contains("couldn't be read"),
            "{args}: {}",
            err.message
        );
    }
}

#[test]
fn a_clone_without_a_base_commit_keeps_its_jobs() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("no-base", &[], &builder, true);
    git(
        &r.project,
        &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"],
    );
    let (parts, lines, _) = card(&r, json!({"withParts": true}));
    assert!(parts.iter().any(|id| id.starts_with("job:")), "{parts:?}");
    assert!(!lines.iter().any(|l| l == UNREAD), "{lines:?}");
    r.checks
        .call(
            &agent_caller(),
            ops::CHECKS_UPGRADES_LIST,
            &json!({"path": r.path()}),
        )
        .expect("a list");
}

struct Committer {
    project: PathBuf,
}

impl DelegateRunner for Committer {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let at = args.iter().position(|a| a == "--folder").unwrap();
        let folder = Path::new(&args[at + 1]);
        std::fs::write(folder.join("deny.toml"), "[bans]\n").unwrap();
        git(folder, &["add", "deny.toml"]);
        git(folder, &["commit", "-q", "-m", "deny"]);
        lose_objects(&self.project);
        (0, String::new(), "done\n".to_string())
    }
}

#[test]
fn a_built_commit_that_cannot_be_read_is_judged_by_a_later_sweep() {
    let r = real_rig("judge", &[], &FakeBuilder::new(0, Gate::open()), true);
    let linked = || {
        let runner = Arc::new(Committer {
            project: r.project.clone(),
        });
        r.linked(runner, Arc::new(|| false), Arc::new(GitWorktrees))
    };
    let first = linked();
    first
        .start_job(&r.path(), job(POLICY).unwrap(), None)
        .expect("start");
    wait(&first);
    let unread = |when: &str| {
        let got = row(&r, POLICY);
        assert_eq!(got.state, JobState::Failed, "{when}");
        let error = got.error.unwrap_or_default();
        assert!(error.contains("couldn't be read"), "{when}: {error}");
    };
    unread("when the builder ended");
    first.sweep_upgrades();
    unread("after a sweep that read nothing");
    let again = linked();
    unread("after a restart");
    find_objects(&r.project);
    again.sweep_upgrades();
    let got = row(&r, POLICY);
    let builder = got.builder.expect("a builder");
    assert_eq!(got.state, JobState::Filled, "{:?}", builder.error);
    assert_eq!(got.error, None);
    assert_eq!(builder.state, BuildState::Done);
    let head = git(Path::new(&builder.folder), &["rev-parse", "HEAD"]);
    assert_eq!(builder.head, Some(head));
}

#[test]
fn a_commit_put_off_before_it_was_read_stays_put_off() {
    let r = real_rig("put-off", &[], &FakeBuilder::new(0, Gate::open()), true);
    let runner = Arc::new(Committer {
        project: r.project.clone(),
    });
    let ops = r.linked(runner, Arc::new(|| true), Arc::new(GitWorktrees));
    let spec = job(POLICY).unwrap();
    ops.start_job(&r.path(), spec, None).expect("start");
    wait(&ops);
    let folder = PathBuf::from(row(&r, POLICY).builder.unwrap().folder);
    ops.decline_job(&r.path(), spec).expect("declined");
    find_objects(&r.project);
    ops.sweep_upgrades();
    assert_eq!(row(&r, POLICY).state, JobState::Declined);
    assert!(folder.join("deny.toml").exists());
}

#[test]
fn a_full_disk_when_a_job_ends_does_not_hold_the_next_one() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("full-disk", &builder, true);
    allow(&r, &[FMT, DENY]);
    builder.gate.wait_entered(1);
    let full = [FILE, upgrades::FILE].map(|f| r.data.join(f).with_extension("json.tmp"));
    for file in &full {
        std::fs::create_dir(file).unwrap();
    }
    builder.gate.release();
    r.wait_builder();
    r.checks.sweep_upgrades();
    assert_eq!(builder.jobs().len(), 1);
    assert_eq!(waiting(&r).len(), 2);
    for file in &full {
        std::fs::remove_dir(file).unwrap();
    }
    r.checks.sweep_upgrades();
    r.wait_builder();
    assert_eq!(row(&r, FMT).state, JobState::Unfilled);
    assert_eq!(builder.jobs().len(), 2);
    assert!(waiting(&r).is_empty());
}

#[test]
fn a_job_file_that_cannot_be_read_starts_and_drops_nothing() {
    for state in [QueueState::Pending, QueueState::Started] {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of("job-file", &builder, false);
        allow(&r, &[FMT]);
        if state == QueueState::Started {
            mark_started(&r);
        }
        r.acting.store(true, Ordering::SeqCst);
        let file = r.data.join(upgrades::FILE);
        std::fs::write(&file, "[{").unwrap();
        r.checks.sweep_upgrades();
        assert!(r.trees.added.lock().unwrap().is_empty(), "{state:?}");
        let kept = waiting(&r);
        assert_eq!(kept.len(), 1, "{state:?}: the yes was dropped");
        assert_eq!(kept[0].state, state);
        assert_eq!(kept[0].error.is_some(), state == QueueState::Pending);
        std::fs::remove_file(&file).unwrap();
        r.checks.sweep_upgrades();
        r.wait_builder();
        assert_eq!(builder.jobs().len(), 1, "{state:?}");
    }
}

#[test]
fn a_consent_store_that_cannot_be_read_keeps_the_yes() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("consent-store", &builder, false);
    allow(&r, &[FMT]);
    r.acting.store(true, Ordering::SeqCst);
    let sql = |text: &str| r.consent.store().run_sql_for_tests(text);
    sql("ALTER TABLE consents RENAME TO away");
    r.checks.sweep_upgrades();
    assert!(builder.jobs().is_empty());
    assert_eq!(waiting(&r).len(), 1, "the yes was dropped");
    assert_eq!(waiting(&r)[0].state, QueueState::Pending);
    assert!(waiting(&r)[0].error.is_some());
    sql("ALTER TABLE away RENAME TO consents");
    r.checks.sweep_upgrades();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
}

struct PanicsOnce {
    trees: Arc<FakeTrees>,
    panics: AtomicBool,
}

impl Worktrees for PanicsOnce {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        self.trees.add(project, branch, folder, base)
    }

    fn head(&self, folder: &Path) -> Option<String> {
        self.trees.head(folder)
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        assert!(!self.panics.swap(false, Ordering::SeqCst), "the scan broke");
        self.trees.tree(repo, rev)
    }
}

#[test]
fn a_panic_after_a_claim_gives_the_claim_up() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("panic-claim", &builder, false);
    allow(&r, &[FMT]);
    let trees = Arc::new(PanicsOnce {
        trees: r.trees.clone(),
        panics: AtomicBool::new(true),
    });
    let ops = r.linked(builder.clone(), Arc::new(|| true), trees);
    ops.sweep_upgrades();
    assert!(builder.jobs().is_empty());
    assert_eq!(waiting(&r)[0].state, QueueState::Started);
    ops.sweep_upgrades();
    wait(&ops);
    assert_eq!(builder.jobs().len(), 1);
}

struct BreaksFirst {
    runs: AtomicUsize,
    builder: Arc<FakeBuilder>,
}

impl DelegateRunner for BreaksFirst {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let earlier = self.runs.fetch_add(1, Ordering::SeqCst);
        assert!(earlier > 0, "the builder broke");
        self.builder.run(args)
    }
}

#[test]
fn a_builder_that_panicked_does_not_hold_the_next_job() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("panic-builder", &builder, false);
    allow(&r, &[FMT, DENY]);
    let runner = Arc::new(BreaksFirst {
        runs: AtomicUsize::new(0),
        builder: builder.clone(),
    });
    let ops = r.linked(runner, Arc::new(|| true), r.trees.clone());
    ops.sweep_upgrades();
    wait(&ops);
    let broken = row(&r, FMT);
    assert_eq!(broken.state, JobState::Failed);
    assert!(broken.builder.unwrap().error.is_some());
    ops.sweep_upgrades();
    wait(&ops);
    assert_eq!(builder.jobs().len(), 1);
    assert!(waiting(&r).is_empty());
}

fn not_now(r: &Rig, id: &str) {
    let args = json!({"path": r.path(), "job": id, "answer": "not_now"});
    r.checks
        .call(&app_caller(), ops::CHECKS_UPGRADES_ANSWER, &args)
        .expect("not now");
}

#[test]
fn not_now_takes_a_waiting_job_out_of_the_queue() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("not-now", &builder, false);
    allow(&r, &[FMT, DENY]);
    not_now(&r, FMT);
    let left: Vec<String> = waiting(&r).into_iter().map(|w| w.job).collect();
    assert_eq!(left, [DENY]);
    r.acting.store(true, Ordering::SeqCst);
    r.checks.sweep_upgrades();
    r.wait_builder();
    assert_eq!(r.trees.added.lock().unwrap().clone(), [branch_for(DENY)]);
    assert_eq!(row(&r, FMT).state, JobState::Declined);
}

#[test]
fn not_now_wins_over_a_start_that_is_under_way() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("not-now-late", &builder, false);
    allow(&r, &[FMT]);
    r.trees.adding.hold();
    r.acting.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let start = s.spawn(|| r.checks.resume_setup_queues());
        r.trees.adding.wait_entered(1);
        not_now(&r, FMT);
        r.trees.adding.release();
        start.join().unwrap();
    });
    r.wait_builder();
    assert!(builder.jobs().is_empty());
    assert_eq!(row(&r, FMT).state, JobState::Declined);
    assert_eq!(r.trees.removed.lock().unwrap().clone(), [branch_for(FMT)]);
    assert!(waiting(&r).is_empty());
}
