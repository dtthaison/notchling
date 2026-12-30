use super::setup_claude_tests::{on_claude, seats, Seats};
use super::setup_commit_tests::{editor, folder_of, trees};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue_tests::{allow, git, real_rig, row};
use super::setup_room_tests::{linked_in, seat, sweep, waiting, waits_behind, Limits};
use crate::checks_mistakes_build::{GitWorktrees, Worktrees, WORKTREES};
use crate::checks_ops::ChecksOps;
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::{to_json, Outcome};
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use notchling_work::checks::upgrades::{branch_for, JobState};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const FULL: &str = "every account is at its limit";
const HOUR_MS: i64 = 3_600_000;

pub(super) fn no_room(tool: Tool, ran_on: &[&str]) -> String {
    let mut outcome = Outcome::new(tool);
    outcome.error = Some(FULL.into());
    outcome.code = Some("no_room".into());
    outcome.attempt_accounts = ran_on.iter().map(|id| id.to_string()).collect();
    to_json(&outcome)
}

struct Limited {
    says: String,
    edits: bool,
    runs: AtomicUsize,
    folders: Mutex<Vec<PathBuf>>,
}

fn limited(says: String, edits: bool) -> Arc<Limited> {
    Arc::new(Limited {
        says,
        edits,
        runs: AtomicUsize::new(0),
        folders: Mutex::default(),
    })
}

impl DelegateRunner for Limited {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let run = self.runs.fetch_add(1, Ordering::SeqCst);
        let folder = folder_of(args);
        if self.edits {
            std::fs::write(folder.join("half.txt"), format!("try {run}\n")).unwrap();
        }
        self.folders.lock().unwrap().push(folder.to_path_buf());
        (1, self.says.clone(), String::new())
    }
}

fn rig(tag: &str) -> Rig {
    real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false)
}

fn next_sweep(r: &Rig, ops: &ChecksOps) {
    r.clock.fetch_add(HOUR_MS, Ordering::SeqCst);
    sweep(ops);
}

fn branch_at(folder: &Path) -> String {
    git(folder, &["symbolic-ref", "--short", "HEAD"])
}

fn kept_folders(r: &Rig) -> usize {
    std::fs::read_dir(r.data.join(WORKTREES)).map_or(0, |found| found.count())
}

#[test]
fn a_run_that_changed_files_before_its_limit_keeps_them_and_waits() {
    for (tag, says) in [
        ("untold", no_room(Tool::Claude, &[])),
        ("claude", no_room(Tool::Claude, &["acct-1"])),
        ("codex", no_room(Tool::Codex, &["a"])),
        ("agy", no_room(Tool::Agy, &["a", "b"])),
    ] {
        let r = rig(&format!("limit-{tag}"));
        allow(&r, &[FMT]);
        let runner = limited(says, true);
        let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
        for run in 0..2 {
            next_sweep(&r, &ops);
            waits_behind(&r, &[FMT], FULL);
            let folder = runner.folders.lock().unwrap()[run].clone();
            let kept = std::fs::read_to_string(folder.join("half.txt")).unwrap();
            assert_eq!(kept, format!("try {run}\n"), "{tag}");
            let said = waiting(&r)[0].error.clone().unwrap();
            for made in &runner.folders.lock().unwrap()[..] {
                assert!(said.contains(&made.display().to_string()), "{said}");
                assert!(said.contains(&branch_at(made)), "{said}");
            }
        }
        let folders = runner.folders.lock().unwrap().clone();
        assert_ne!(folders[0], folders[1], "{tag}");
    }
}

#[test]
fn a_job_ends_after_three_tries_that_reached_a_limit() {
    for (tag, edits) in [("edits", true), ("reads", false)] {
        let r = rig(&format!("three-{tag}"));
        allow(&r, &[FMT]);
        let runner = limited(no_room(Tool::Claude, &["acct-1"]), edits);
        let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
        for run in 1..=2 {
            next_sweep(&r, &ops);
            assert_eq!(runner.runs.load(Ordering::SeqCst), run, "{tag}");
            waits_behind(&r, &[FMT], FULL);
            assert_eq!(kept_folders(&r), if edits { run } else { 0 }, "{tag}");
        }
        next_sweep(&r, &ops);
        next_sweep(&r, &ops);
        assert_eq!(runner.runs.load(Ordering::SeqCst), 3, "{tag}");
        assert!(waiting(&r).is_empty(), "{tag}");
        let ended = row(&r, FMT);
        assert_eq!(ended.state, JobState::Failed, "{tag}");
        let built = ended.builder.unwrap();
        let error = built.error.unwrap();
        assert!(error.contains("limit 3 times"), "{error}");
        assert!(Path::new(&built.folder).is_dir(), "{tag}: its folder went");
        assert_eq!(kept_folders(&r), if edits { 3 } else { 1 }, "{tag}");
        for folder in runner.folders.lock().unwrap().iter().filter(|_| edits) {
            assert!(error.contains(&branch_at(folder)), "{error}");
        }
    }
}

#[test]
fn a_job_that_ended_at_its_limits_lets_the_next_one_start() {
    let r = rig("three-next");
    allow(&r, &[FMT, DENY]);
    let runner = limited(no_room(Tool::Codex, &["a"]), true);
    let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
    for _ in 0..8 {
        next_sweep(&r, &ops);
    }
    assert_eq!(runner.runs.load(Ordering::SeqCst), 6);
    assert!(waiting(&r).is_empty());
    for id in [FMT, DENY] {
        assert_eq!(row(&r, id).state, JobState::Failed);
    }
}

#[test]
fn a_later_wait_still_says_where_the_work_is() {
    let r = rig("limit-later");
    let limits = Limits::new(&r, &[], Vec::new());
    limits.files(false);
    allow(&r, &[FMT]);
    let runner = limited(no_room(Tool::Codex, &["a"]), true);
    let ops = linked_in(&r, runner.clone(), limits.picker(), trees(&r));
    next_sweep(&r, &ops);
    limits.files(true);
    next_sweep(&r, &ops);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 1);
    waits_behind(&r, &[FMT], "gpt-6-sol: limit reached");
    let folder = runner.folders.lock().unwrap()[0].clone();
    waits_behind(&r, &[FMT], &folder.display().to_string());
}

#[test]
fn a_run_at_its_limit_that_changed_nothing_leaves_no_folder() {
    let r = rig("limit-nothing");
    allow(&r, &[FMT]);
    let runner = limited(no_room(Tool::Claude, &["acct-1"]), false);
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    next_sweep(&r, &ops);
    waits_behind(&r, &[FMT], FULL);
    assert_eq!(kept_folders(&r), 0);
    assert!(!GitWorktrees.branch_exists(&r.project, &branch_for(FMT)));
}

fn at_limit() -> FakeRun {
    let init = r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#;
    let said = json!({
        "type": "result",
        "subtype": "success",
        "is_error": true,
        "result": "Claude AI usage limit reached|1800086400",
    });
    let mut run = FakeRun::ok(&[init, &said.to_string()]);
    run.exit.code = Some(1);
    run.pid = Some(4242);
    run
}

fn refuse_after(seats: &Arc<Seats>, r: &Rig, code: &'static str) -> Box<dyn FnOnce() + Send> {
    let (seats, data) = (seats.clone(), r.data.join(WORKTREES));
    Box::new(move || {
        for made in std::fs::read_dir(&data).unwrap().flatten() {
            std::fs::write(made.path().join("half.txt"), "half\n").unwrap();
        }
        let refused = json!({"code": code, "message": "c@x.com can't run it now."});
        *seats.refusal.lock().unwrap() = Some(refused);
    })
}

#[test]
fn a_claude_job_at_its_limit_with_no_other_account_keeps_what_it_did() {
    for code in ["limit_reached", "signed_out"] {
        let r = rig(&format!("claude-{code}"));
        let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
        limits.files(true);
        allow(&r, &[FMT]);
        let (seats, call) = seats(None);
        let spawner = Arc::new(FakeSpawner::new());
        let runner = Arc::new(on_claude(&limits, &spawner, call));
        let ops = linked_in(&r, runner, limits.picker(), trees(&r));
        for run in 1..=3 {
            *seats.refusal.lock().unwrap() = None;
            spawner.on_spawn(refuse_after(&seats, &r, code));
            spawner.push(at_limit());
            next_sweep(&r, &ops);
            assert_eq!(spawner.specs().len(), run, "{code}");
            assert_eq!(kept_folders(&r), run, "{code}: a folder went");
            assert_eq!(waiting(&r).len(), usize::from(run < 3), "{code}");
        }
        let ended = row(&r, FMT);
        assert_eq!(ended.state, JobState::Failed, "{code}");
        let error = ended.builder.unwrap().error.unwrap();
        assert!(error.contains("limit 3 times"), "{code}: {error}");
        assert!(!error.contains("c@x.com"), "{error}");
    }
}

#[test]
fn a_run_that_ended_for_another_reason_still_ends_its_job() {
    let r = rig("limit-other");
    allow(&r, &[FMT]);
    let runner = editor(|folder| {
        std::fs::write(folder.join("half.txt"), "half\n").unwrap();
        1
    });
    let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
    sweep(&ops);
    sweep(&ops);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 1);
    assert_eq!(row(&r, FMT).state, JobState::Failed);
    assert_eq!(kept_folders(&r), 1);
}
