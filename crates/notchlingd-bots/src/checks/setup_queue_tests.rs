use super::setup_parts_review_tests::{part_of, rig_with, rust_files, FakeBuilder, Gate, Rig};
use super::setup_queue::SetupQueue;
use crate::checks_asks::ChecksAsks;
use crate::checks_mistakes_build::{folder_for, AddError, GitWorktrees, Worktrees, BASE};
use crate::checks_upgrades::project_key;
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_engine::consent::State as ConsentState;
use notchling_local_api::ops;
use notchling_work::checks::files::{DiskFiles, Files, Listing};
use notchling_work::checks::ledger::Builder;
use notchling_work::checks::runner::Verdict;
use notchling_work::checks::upgrades::{branch_for, job, JobState, Jobs, Row, VERSION};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const DAY_MS: i64 = 86_400_000;
const SESSIONS_OFF: &str = "Sessions are off. Turn Sessions on in Settings > Permissions.";

pub(super) fn part(job: &str) -> String {
    format!("job:{job}")
}

pub(super) fn rig_of(tag: &str, builder: &Arc<FakeBuilder>, acting: bool) -> Rig {
    rig_with(
        tag,
        &rust_files(),
        builder.clone(),
        acting,
        Verdict::Pass,
        true,
    )
}

pub(super) fn allow(r: &Rig, jobs: &[&str]) -> (String, Value) {
    let parts: Vec<String> = jobs.iter().map(|j| part(j)).collect();
    let reply = r.request(json!({ "parts": parts })).expect("request");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let applied = r.allow_parts(&id, json!(parts)).expect("apply");
    (id, applied)
}

fn resume(r: &Rig) {
    r.acting.store(true, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
}

pub(super) fn row(r: &Rig, id: &str) -> Row {
    Jobs::new(&r.data).get(&r.path(), id).expect("a job row")
}

pub(super) fn mark_started(r: &Rig) {
    let file = r.data.join(super::setup_queue::FILE);
    let mut rows: Vec<Value> = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    rows[0]["state"] = json!("started");
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
}

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=no-hooks",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", dir.join("no.gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit_base(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main", "--template="]);
    git(dir, &["add", "-A", "-f"]);
    git(dir, &["commit", "-q", "-m", "base"]);
    git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(
        dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
}

fn fake_cargo(home: &Path) {
    let bin = home.join(".cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

pub(super) fn real_rig(
    tag: &str,
    more: &[(&'static str, &'static str)],
    builder: &Arc<FakeBuilder>,
    acting: bool,
) -> Rig {
    let mut files = rust_files();
    files.retain(|(path, _)| !path.starts_with(".git/"));
    files.extend_from_slice(more);
    let mut r = rig_with(tag, &files, builder.clone(), acting, Verdict::Pass, true);
    fake_cargo(&r.home);
    commit_base(&r.project);
    let flag = r.acting.clone();
    r.checks = r.linked(
        builder.clone(),
        Arc::new(move || flag.load(Ordering::SeqCst)),
        Arc::new(GitWorktrees),
    );
    r.asks = ChecksAsks::new(r.consent.clone(), r.checks.clone());
    r
}

#[cfg(target_os = "macos")]
#[test]
fn a_rig_runs_checks_with_the_home_of_its_fixture() {
    use crate::consent_testkit::app_caller;
    if !notchling_work::checks::runner::sandbox_available() {
        return;
    }
    let r = real_rig("home", &[], &FakeBuilder::new(0, Gate::open()), false);
    std::fs::create_dir_all(r.project.join(".notchling")).unwrap();
    std::fs::write(r.project.join("home.sh"), "echo $HOME $CARGO_HOME\n").unwrap();
    std::fs::write(
        r.project.join(".notchling/checks.json"),
        r#"{"version":1,"sets":{"fast":{"steps":[{"id":"home","run":["sh","home.sh"]}]}},"env":{"pass":["HOME","CARGO_HOME"]}}"#,
    )
    .unwrap();
    let path = json!({"path": r.path()});
    let shown = r
        .checks
        .call(&agent_caller(), ops::CHECKS_CONFIG_GET, &path)
        .expect("config");
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": r.path(), "set": "fast", "hash": shown["sets"][0]["hash"]}),
        )
        .expect("approve");
    let ran = r
        .checks
        .call(&agent_caller(), ops::CHECKS_RUN, &path)
        .expect("run");
    let output = ran["run"]["result"]["steps"][0]["output"].as_str();
    assert_eq!(
        output.map(str::trim),
        Some(r.home.display().to_string().as_str()),
        "{ran}"
    );
}

fn worktree_of(r: &Rig, branch: &str) -> PathBuf {
    folder_for(&r.data, &format!("{}-{branch}", project_key(&r.path())))
}

fn attempt(r: &Rig) -> Builder {
    let spec = job(FMT).unwrap();
    r.checks.start_job(&r.path(), spec, None).expect("start");
    r.wait_builder();
    row(r, FMT).builder.expect("a builder")
}

#[test]
fn a_job_starts_in_a_real_repository_that_vendors_a_package() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let vendored = [
        (
            "vendor/gpui/Cargo.toml",
            "[package]\nname = \"gpui\"\nversion = \"0.2.2\"\n",
        ),
        ("vendor/gpui/src/lib.rs", "pub fn g() {}\n"),
    ];
    let r = real_rig("real-vendor", &vendored, &builder, true);
    let (_, applied) = allow(&r, &[FMT]);
    assert_eq!(
        part_of(&applied["parts"], &part(FMT))["state"],
        "started",
        "{applied}"
    );
    builder.gate.release();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
    assert!(!builder.briefs()[0].contains("vendor/gpui"));
}

#[test]
fn the_base_tree_and_the_folder_scan_list_and_read_the_same_files() {
    let tmp = crate::limits_ops_tests::TempDir::new("one-scan");
    let dir = tmp.path("repo");
    let long = "a-long-folder-name-that-fills-the-pipe".repeat(3);
    let mut files: Vec<String> = (0..900).map(|n| format!("src/{long}/f{n}.rs")).collect();
    for path in [
        "vendor/gpui/Cargo.toml",
        "web/dist/package.json",
        ".hidden/Cargo.toml",
        ".claude/worktrees/one/Cargo.toml",
        ".claude/skills/a.md",
        ".github/workflows/ci.yml",
        ".gitignore",
        "Cargo.toml",
    ] {
        files.push(path.to_string());
    }
    for path in &files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x\n").unwrap();
    }
    std::fs::write(dir.join("Cargo.lock"), "0123456789abcde\n".repeat(20_000)).unwrap();
    std::fs::write(dir.join("notes.txt"), [b'a', 0xff, b'b']).unwrap();
    std::fs::write(dir.join("a b.txt"), "").unwrap();
    std::os::unix::fs::symlink("Cargo.toml", dir.join("linked.toml")).unwrap();
    commit_base(&dir);

    let disk = DiskFiles::new(&dir);
    let tree = GitWorktrees.tree(&dir, BASE).expect("a tree");
    let mut listed = tree.list().paths;
    listed.sort();
    assert_eq!(listed.len(), 907, "{:?}", listed.last());
    assert_eq!(listed, disk.list().paths);
    for path in ["Cargo.lock", "gone.txt", "notes.txt", "a b.txt", "none"] {
        assert_eq!(
            tree.read(path, usize::MAX),
            disk.read(path, usize::MAX),
            "{path}"
        );
    }
}

#[test]
fn a_yes_holds_when_the_daemon_stopped_during_allow() {
    for started in [false, true] {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of("yes-crash", &builder, false);
        let (id, _) = allow(&r, &[FMT]);
        r.consent.store().run_sql_for_tests(
            "UPDATE consents SET state = 'applying', result = NULL, closed_ms = NULL",
        );
        r.consent.store().restart(r.consent.now()).unwrap();
        assert_eq!(
            r.consent.get_row(&id).unwrap().state,
            ConsentState::Withdrawn
        );
        if started {
            mark_started(&r);
        }
        resume(&r);
        assert_eq!(builder.jobs().len(), 1, "{:?}", row(&r, FMT).error);
    }
}

#[test]
fn a_card_withdrawn_before_its_yes_was_used_starts_nothing() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("no-yes", &builder, false);
    allow(&r, &[FMT]);
    r.consent
        .store()
        .run_sql_for_tests("UPDATE consents SET state = 'withdrawn', used_op_id = NULL");
    resume(&r);
    assert!(builder.jobs().is_empty());
    assert_eq!(row(&r, FMT).state, JobState::Failed);
}

#[test]
fn a_second_resume_leaves_a_launch_alone() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("two-resumes", &builder, false);
    allow(&r, &[FMT, DENY]);
    r.trees.adding.hold();
    r.acting.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let first = s.spawn(|| r.checks.resume_setup_queues());
        r.trees.adding.wait_entered(1);
        r.checks.resume_setup_queues();
        assert_eq!(r.trees.adding.entered(), 1, "a second launch began");
        r.trees.adding.release();
        first.join().unwrap();
    });
    builder.gate.wait_entered(2);
    r.wait_builder();
    assert_eq!(
        r.trees.added.lock().unwrap().clone(),
        vec![branch_for(FMT), branch_for(DENY)]
    );
    assert!(r.trees.removed.lock().unwrap().is_empty());
}

#[test]
fn a_row_this_process_claimed_is_no_leftover() {
    let tmp = crate::limits_ops_tests::TempDir::new("claimed-row");
    let dir = tmp.path("data");
    let queue = SetupQueue::new(&dir);
    let item = (FMT.to_string(), VERSION, "a".repeat(64));
    queue.enqueue("p", "c1", vec![item], 1).unwrap();
    assert!(queue.claim_next("p", true).unwrap().is_some());
    assert!(queue.started_rows().unwrap().is_empty());
    assert_eq!(SetupQueue::new(&dir).started_rows().unwrap().len(), 1);
}

#[test]
fn a_locked_leftover_stays_and_its_job_takes_a_free_name() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("locked", &[], &builder, false);
    allow(&r, &[FMT]);
    mark_started(&r);
    let branch = branch_for(FMT);
    let folder = worktree_of(&r, &branch);
    let at = folder.display().to_string();
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    git(
        &r.project,
        &["worktree", "add", "-q", "-b", &branch, &at, BASE],
    );
    git(&r.project, &["worktree", "lock", &at]);
    std::fs::write(folder.join("mine.txt"), "not committed\n").unwrap();

    resume(&r);
    assert_eq!(builder.jobs().len(), 1, "{:?}", row(&r, FMT).error);
    let used = row(&r, FMT).builder.expect("a builder").branch;
    assert_eq!(used, format!("{branch}-1000000"));
    assert!(folder.join("mine.txt").exists());
    assert!(GitWorktrees.branch_exists(&r.project, &branch));
}

fn after_a_repair(work: &str, clear: &dyn Fn(&Rig)) -> bool {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("attempts", &[], &builder, true);
    let old = attempt(&r);
    let folder = PathBuf::from(&old.folder);
    assert!(!folder.exists(), "an empty attempt keeps its checkout");
    let again = [
        "worktree",
        "add",
        "-q",
        "-b",
        &old.branch,
        &old.folder,
        BASE,
    ];
    git(&r.project, &again);
    if work.contains("off the branch") {
        git(&folder, &["checkout", "-q", "--detach"]);
    }
    if work != "nothing" {
        std::fs::write(folder.join("mine.txt"), "repair\n").unwrap();
    }
    if work.contains("commit") {
        git(&folder, &["add", "mine.txt"]);
        git(&folder, &["commit", "-q", "-m", "repair"]);
    }
    if work.contains("two") {
        git(&folder, &["branch", "rescue"]);
    }
    clear(&r);
    let there = folder.exists();
    assert_eq!(
        GitWorktrees.branch_exists(&r.project, &old.branch),
        there,
        "{work}"
    );
    there
}

#[test]
fn an_old_attempt_goes_only_when_its_work_is_somewhere_else() {
    let again = |r: &Rig| {
        let old = row(r, FMT).builder.unwrap().branch;
        assert_ne!(attempt(r).branch, old);
    };
    let not_now = |r: &Rig| {
        r.checks
            .decline_job(&r.path(), job(FMT).unwrap())
            .expect("declined");
    };
    for (work, kept) in [
        ("nothing", false),
        ("a file", true),
        ("a commit", true),
        ("a commit off the branch", true),
        ("a commit on two branches", false),
    ] {
        assert_eq!(after_a_repair(work, &again), kept, "again: {work}");
        assert_eq!(after_a_repair(work, &not_now), kept, "not now: {work}");
    }
}

#[test]
fn a_waiting_job_says_what_it_waits_for() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("why-wait", &builder, false);
    let (_, applied) = allow(&r, &[FMT]);
    let queued = part_of(&applied["parts"], &part(FMT));
    assert_eq!(queued["state"], "queued");
    assert_eq!(queued["waitsFor"], "sessions");
    let listed = || {
        let args = json!({"path": r.path()});
        r.checks
            .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
            .expect("list")
    };
    let reply = listed();
    assert_eq!(reply["waiting"][0]["waitsFor"], "sessions", "{reply}");
    assert_eq!(reply["waiting"][0]["item"], job(FMT).unwrap().item.as_str());
    let text = crate::checks_upgrades_cli::text_for(&reply);
    assert!(
        text.contains(&format!("{FMT}  waiting  {SESSIONS_OFF}\n\nSetup ")),
        "{text}"
    );
    r.acting.store(true, Ordering::SeqCst);
    assert!(listed()["waiting"][0].get("waitsFor").is_none());
}

#[test]
fn a_yes_over_seven_days_old_says_so() {
    for (days, want) in [
        (8, "Your yes is over 7 days old; run setup again."),
        (1, "that waiting job's consent card was not found"),
    ] {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of("old-yes", &builder, false);
        allow(&r, &[FMT]);
        r.consent.store().run_sql_for_tests("DELETE FROM consents");
        r.clock.fetch_add(days * DAY_MS, Ordering::SeqCst);
        resume(&r);
        assert!(builder.jobs().is_empty());
        assert_eq!(row(&r, FMT).error.as_deref(), Some(want));
    }
}

#[test]
fn a_resume_that_panicked_does_not_stop_later_ones() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = rig_of("panic-resume", &builder, false);
    allow(&r, &[FMT]);
    let link = Arc::new(AtomicUsize::new(0));
    let state = link.clone();
    r.checks = r.linked(
        builder.clone(),
        Arc::new(move || match state.load(Ordering::SeqCst) {
            0 => false,
            1 => panic!("the link broke"),
            _ => true,
        }),
        r.trees.clone(),
    );
    link.store(1, Ordering::SeqCst);
    let first = std::panic::AssertUnwindSafe(|| r.checks.resume_setup_queues());
    assert!(std::panic::catch_unwind(first).is_err());
    link.store(2, Ordering::SeqCst);
    r.checks.resume_setup_queues();
    r.wait_builder();
    assert_eq!(builder.jobs().len(), 1);
}

#[test]
fn a_row_whose_write_failed_gives_up_its_claim() {
    for ended in [false, true] {
        let tmp = crate::limits_ops_tests::TempDir::new("claim-gone");
        let dir = tmp.path("data");
        let queue = SetupQueue::new(&dir);
        let item = (FMT.to_string(), VERSION, "a".repeat(64));
        queue.enqueue("p", "c1", vec![item], 1).unwrap();
        assert!(queue.claim_next("p", true).unwrap().is_some());
        let blocker = dir
            .join(super::setup_queue::FILE)
            .with_extension("json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        let wrote = match ended {
            true => queue.remove("p", FMT),
            false => queue.reset_to_pending("p", FMT),
        };
        assert!(wrote.is_err());
        assert_eq!(queue.started_rows().unwrap().len(), 1, "ended: {ended}");
        std::fs::remove_dir(&blocker).unwrap();
        queue.reset_to_pending("p", FMT).unwrap();
        assert_eq!(queue.claim_next("p", true).unwrap().unwrap().job, FMT);
        queue.remove("p", FMT).unwrap();
        assert!(queue.waiting(None).unwrap().is_empty());
    }
}

struct UnreadableFiles;

impl Files for UnreadableFiles {
    fn list(&self) -> Listing {
        Listing::default()
    }

    fn read(&self, _path: &str, _max: usize) -> Option<String> {
        None
    }

    fn failed(&self) -> Option<String> {
        Some("unexpected end of file".to_string())
    }
}

#[derive(Default)]
struct UnreadableBase {
    mended: AtomicBool,
}

impl Worktrees for UnreadableBase {
    fn add(&self, _: &Path, _: &str, _: &Path, _: &str) -> Result<(), AddError> {
        Err("no worktree in this test".to_string().into())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        None
    }

    fn tree(&self, repo: &Path, _rev: &str) -> Option<Box<dyn Files>> {
        Some(match self.mended.load(Ordering::SeqCst) {
            true => Box::new(DiskFiles::new(repo)),
            false => Box::new(UnreadableFiles),
        })
    }
}

#[test]
fn a_base_that_cannot_be_read_drops_no_waiting_job() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = rig_of("unread-wait", &builder, false);
    allow(&r, &[FMT]);
    let flag = r.acting.clone();
    r.checks = r.linked(
        builder.clone(),
        Arc::new(move || flag.load(Ordering::SeqCst)),
        Arc::new(UnreadableBase::default()),
    );
    resume(&r);
    assert!(builder.jobs().is_empty());
    let queue = SetupQueue::new(&r.data);
    let waiting = queue.waiting(None).unwrap();
    assert_eq!(waiting.len(), 1, "the yes was dropped");
    assert_eq!(waiting[0].state, super::setup_queue::QueueState::Pending);
    let args = json!({"path": r.path()});
    let err = r
        .checks
        .call(&agent_caller(), ops::CHECKS_UPGRADES_LIST, &args)
        .expect_err("a failed scan");
    assert!(
        err.message.contains("unexpected end of file"),
        "{}",
        err.message
    );
}

#[test]
fn a_setup_card_says_when_the_base_cannot_be_read() {
    let builder = FakeBuilder::new(0, Gate::open());
    let mut r = rig_of("unread-card", &builder, true);
    let trees = Arc::new(UnreadableBase::default());
    trees.mended.store(true, Ordering::SeqCst);
    r.checks = r.linked(builder.clone(), Arc::new(|| true), trees.clone());
    r.asks = ChecksAsks::new(r.consent.clone(), r.checks.clone());
    let reply = r
        .request(json!({"parts": [part(FMT)]}))
        .expect("a card while git reads");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    trees.mended.store(false, Ordering::SeqCst);
    let failed = r
        .allow_parts(&id, json!([part(FMT)]))
        .expect_err("nothing was applied");
    let data = failed.data.expect("parts");
    let got = part_of(&data["parts"], &part(FMT));
    assert_eq!(got["state"], "failed", "{got}");
    assert!(got["error"]
        .as_str()
        .unwrap()
        .contains("unexpected end of file"));
    let err = r
        .request(json!({"parts": [part(DENY)]}))
        .expect_err("no card from a failed scan");
    assert!(
        err.message.contains("unexpected end of file"),
        "{}",
        err.message
    );
}
