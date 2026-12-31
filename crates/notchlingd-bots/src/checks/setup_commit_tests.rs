use super::setup_branch_tests::{fill, job_in};
use super::setup_claude_tests::{built, on_claude, seats};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue_tests::{allow, git, real_rig, row};
use super::setup_room_tests::{linked_in, says, seat, sweep, waiting, Limits};
use crate::checks_mistakes_build::commit::{self, NotCommitted, Work};
use crate::checks_mistakes_build::{AddError, GitWorktrees, Worktrees};
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_engine::delegate::options::Tool;
use notchling_engine::tools::codex::fake::FakeSpawner;
use notchling_local_api::ops;
use notchling_work::checks::files::Files;
use notchling_work::checks::ledger::Builder;
use notchling_work::checks::upgrades::{job, JobState};
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const PIN: &str = "rust.toolchain-pin";
const POLICY: &str = "rust.cargo-deny";

type Edit = Box<dyn Fn(&Path) -> i32 + Send + Sync>;

pub(super) struct Editor {
    edit: Edit,
    pub(super) runs: AtomicUsize,
}

pub(super) fn editor(edit: impl Fn(&Path) -> i32 + Send + Sync + 'static) -> Arc<Editor> {
    Arc::new(Editor {
        edit: Box::new(edit),
        runs: AtomicUsize::new(0),
    })
}

pub(super) fn folder_of(args: &[String]) -> &Path {
    let at = args.iter().position(|a| a == "--folder").unwrap();
    Path::new(&args[at + 1])
}

impl DelegateRunner for Editor {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let code = (self.edit)(folder_of(args));
        (code, String::new(), "done\n".to_string())
    }
}

struct Quits {
    stopped: AtomicBool,
    runs: AtomicUsize,
}

impl DelegateRunner for Quits {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.runs.fetch_add(1, Ordering::SeqCst);
        self.stopped.store(true, Ordering::SeqCst);
        let code = fill_both(folder_of(args));
        (code, String::new(), String::new())
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

pub(super) struct Trees {
    home: PathBuf,
}

pub(super) fn trees(r: &Rig) -> Arc<Trees> {
    Arc::new(Trees {
        home: r.home.clone(),
    })
}

impl Trees {
    fn with_env<T>(&self, run: impl FnOnce(commit::Env<'_>) -> T) -> T {
        let config = self.home.join("no.gitconfig");
        run(&[
            ("HOME", self.home.as_os_str()),
            ("GIT_CONFIG_GLOBAL", config.as_os_str()),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ])
    }
}

impl Worktrees for Trees {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        GitWorktrees.add(project, branch, folder, base)
    }

    fn head(&self, folder: &Path) -> Option<String> {
        GitWorktrees.head(folder)
    }

    fn in_place(&self, project: &Path, folder: &Path) -> Result<bool, String> {
        self.with_env(|env| commit::in_place(project, folder, env))
    }

    fn changed(&self, folder: &Path) -> Result<bool, String> {
        self.with_env(|env| commit::changed(folder, env))
    }

    fn commit(&self, work: &Work<'_>) -> Result<(), NotCommitted> {
        self.with_env(|env| commit::commit(work, env))
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        GitWorktrees.tree(repo, rev)
    }

    fn remove(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        GitWorktrees.remove(project, branch, folder)
    }

    fn discard(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        GitWorktrees.discard(project, branch, folder)
    }

    fn undo_add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        GitWorktrees.undo_add(project, branch, folder)
    }

    fn branch_exists(&self, project: &Path, branch: &str) -> bool {
        GitWorktrees.branch_exists(project, branch)
    }

    fn holds_work(&self, project: &Path, branch: &str, folder: &Path) -> bool {
        GitWorktrees.holds_work(project, branch, folder)
    }

    fn carries(
        &self,
        project: &Path,
        branch: &str,
        commit: &str,
        began_at: Option<&str>,
    ) -> Result<bool, String> {
        GitWorktrees.carries(project, branch, commit, began_at)
    }
}

fn write(folder: &Path, name: &str, text: &str) {
    std::fs::write(folder.join(name), text).unwrap();
}

fn fill_both(folder: &Path) -> i32 {
    write(folder, "deny.toml", "[bans]\n");
    write(
        folder,
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.99.1\"\n",
    );
    0
}

fn rig(tag: &str) -> Rig {
    let r = real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false);
    git(&r.project, &["config", "user.name", "Ada"]);
    git(&r.project, &["config", "user.email", "ada@example.com"]);
    r
}

fn builder(r: &Rig, id: &str) -> Builder {
    row(r, id).builder.expect("a builder")
}

fn log(folder: &str, format: &str) -> Vec<String> {
    let format = format!("--format={format}");
    let out = git(Path::new(folder), &["log", &format, "origin/HEAD..HEAD"]);
    out.lines().map(str::to_string).collect()
}

#[test]
fn ticked_jobs_that_leave_their_change_in_the_folder_are_all_filled() {
    let r = rig("commit-both");
    allow(&r, &[PIN, POLICY]);
    let runner = editor(|folder| {
        fill(folder, job_in(folder));
        0
    });
    let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
    sweep(&ops);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 2);
    assert!(waiting(&r).is_empty());
    let mut commits = Vec::new();
    for id in [PIN, POLICY] {
        let ended = row(&r, id);
        let built = builder(&r, id);
        assert_eq!(ended.state, JobState::Filled, "{:?}", built.error);
        let said = log(&built.folder, "%s|%an|%ae|%cn|%ce");
        let who = "Ada|ada@example.com|Ada|ada@example.com";
        assert_eq!(said.first(), Some(&format!("upgrade {id}|{who}")));
        commits.push(said.len());
        let head = git(Path::new(&built.folder), &["rev-parse", "HEAD"]);
        assert_eq!(built.head, Some(head));
    }
    commits.sort();
    assert_eq!(commits, [1, 2], "the second job is on top of the first");
}

#[test]
fn a_claude_job_that_can_only_edit_fills_its_item() {
    let r = rig("commit-claude");
    let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
    limits.files(true);
    allow(&r, &[POLICY]);
    let (_, call) = seats(None);
    let spawner = Arc::new(FakeSpawner::new());
    let branch = notchling_work::checks::upgrades::branch_for(POLICY);
    let key = crate::checks_upgrades::project_key(&r.path());
    let folder: PathBuf =
        crate::checks_mistakes_build::folder_for(&r.data, &format!("{key}-{branch}"));
    let edits = folder.clone();
    spawner.on_spawn(Box::new(move || {
        fill_both(&edits);
    }));
    spawner.push(built());
    let runner = Arc::new(on_claude(&limits, &spawner, call));
    let ops = linked_in(&r, runner, limits.picker(), trees(&r));
    sweep(&ops);
    assert_eq!(spawner.specs().len(), 1);
    let ended = builder(&r, POLICY);
    assert_eq!(ended.tool, "claude");
    assert_eq!(row(&r, POLICY).state, JobState::Filled, "{:?}", ended.error);
}

#[test]
fn a_job_that_committed_some_of_its_work_gets_one_commit_for_the_rest() {
    let r = rig("commit-rest");
    let runner = editor(|folder| {
        write(folder, "notes.md", "mine\n");
        git(folder, &["add", "notes.md"]);
        git(folder, &["commit", "-q", "-m", "its own"]);
        fill_both(folder)
    });
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    let spec = job(POLICY).unwrap();
    ops.start_job(&r.path(), spec, None).expect("started");
    sweep(&ops);
    let ended = builder(&r, POLICY);
    assert_eq!(row(&r, POLICY).state, JobState::Filled, "{:?}", ended.error);
    let said = log(&ended.folder, "%s");
    assert_eq!(said, [format!("upgrade {POLICY}"), "its own".to_string()]);
}

#[test]
fn a_run_that_failed_leaves_its_change_uncommitted() {
    let r = rig("commit-failed");
    let runner = editor(|folder| fill_both(folder) + 1);
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    let spec = job(POLICY).unwrap();
    ops.start_job(&r.path(), spec, None).expect("started");
    sweep(&ops);
    let ended = builder(&r, POLICY);
    assert_eq!(row(&r, POLICY).state, JobState::Failed);
    assert!(log(&ended.folder, "%s").is_empty());
    assert!(Path::new(&ended.folder).join("deny.toml").exists());
}

#[test]
fn a_ticked_job_that_left_a_secret_ends_with_its_reason_and_the_next_one_runs() {
    let r = rig("commit-secret");
    allow(&r, &[PIN, POLICY]);
    let first = AtomicBool::new(true);
    let runner = editor(move |folder| {
        if first.swap(false, Ordering::SeqCst) {
            write(folder, "app.toml", "password = \"not-a-real-one\"\n");
        }
        fill_both(folder)
    });
    let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
    sweep(&ops);
    sweep(&ops);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 2);
    assert!(waiting(&r).is_empty());
    let (refused, filled) = match row(&r, PIN).state {
        JobState::Filled => (POLICY, PIN),
        _ => (PIN, POLICY),
    };
    assert_eq!(row(&r, filled).state, JobState::Filled);
    assert_eq!(row(&r, refused).state, JobState::Unfilled);
    let ended = builder(&r, refused);
    let error = ended.error.unwrap_or_default();
    assert!(error.contains("app.toml"), "{error}");
    assert!(!error.contains("not-a-real-one"), "{error}");
    assert!(log(&ended.folder, "%s").is_empty());
    assert!(Path::new(&ended.folder).join("app.toml").exists());
}

#[test]
fn a_run_that_ended_with_notchling_is_not_committed_and_starts_no_other() {
    let r = rig("commit-quits");
    allow(&r, &[PIN, POLICY]);
    let quits = Arc::new(Quits {
        stopped: AtomicBool::new(false),
        runs: AtomicUsize::new(0),
    });
    let ops = linked_in(&r, quits.clone(), Arc::new(Pool), trees(&r));
    sweep(&ops);
    sweep(&ops);
    assert_eq!(quits.runs.load(Ordering::SeqCst), 1);
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].error, None);
    let ran = if kept[0].job == PIN { POLICY } else { PIN };
    assert_eq!(row(&r, ran).state, JobState::Failed);
    assert!(log(&builder(&r, ran).folder, "%s").is_empty());
    let runner = editor(fill_both);
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    sweep(&ops);
    assert!(waiting(&r).is_empty());
    assert_eq!(row(&r, &kept[0].job).state, JobState::Filled);
}

#[test]
fn a_change_git_could_not_commit_is_committed_by_a_later_sweep() {
    let r = rig("commit-later");
    let index_lock = |folder: &Path| {
        let at = git(folder, &["rev-parse", "--git-path", "index.lock"]);
        folder.join(at.trim())
    };
    let runner = editor(move |folder| {
        std::fs::write(index_lock(folder), "").unwrap();
        fill_both(folder)
    });
    let ops = linked_in(&r, runner.clone(), Arc::new(Pool), trees(&r));
    let spec = job(POLICY).unwrap();
    ops.start_job(&r.path(), spec, None).expect("started");
    sweep(&ops);
    let ended = builder(&r, POLICY);
    assert_eq!(row(&r, POLICY).state, JobState::Failed);
    let error = ended.error.unwrap_or_default();
    assert!(error.contains("tries again every 10 minutes"), "{error}");
    std::fs::remove_file(index_lock(Path::new(&ended.folder))).unwrap();
    sweep(&ops);
    assert_eq!(row(&r, POLICY).state, JobState::Filled);
    assert_eq!(log(&ended.folder, "%s"), [format!("upgrade {POLICY}")]);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_mistake_builds_change_is_committed_too() {
    let r = rig("commit-mistake");
    let runner = editor(|folder| {
        write(folder, "clippy.toml", "msrv = \"1.80\"\n");
        0
    });
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    let seen = json!({
        "path": r.path(),
        "source": "ci",
        "tool": "clippy",
        "code": "needless_borrow",
        "session": "a",
    });
    let write_it = json!({
        "path": r.path(),
        "fingerprint": "clippy:needless_borrow",
        "answer": "write",
    });
    let call = |op: &str, args| ops.call(&agent_caller(), op, args).expect("a reply");
    call(ops::CHECKS_MISTAKES_RECORD, &seen);
    call(ops::CHECKS_MISTAKES_ANSWER, &write_it);
    sweep(&ops);
    let list = call(ops::CHECKS_MISTAKES_LIST, &json!({}));
    let built = &list["mistakes"][0]["builder"];
    assert_eq!(built["state"], "done", "{built}");
    let folder = built["folder"].as_str().unwrap();
    let said = log(folder, "%s");
    assert_eq!(said, ["make clippy:needless_borrow a check"]);
    assert_eq!(
        git(Path::new(folder), &["status", "--porcelain"]).trim(),
        ""
    );
}

#[test]
fn an_address_in_a_runs_error_is_saved_masked() {
    let r = rig("mask-row");
    let said = "ada@example.com has no room";
    let runner = says(1, "", said);
    let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
    let spec = job(POLICY).unwrap();
    ops.start_job(&r.path(), spec, None).expect("started");
    sweep(&ops);
    let error = builder(&r, POLICY).error.unwrap_or_default();
    assert_eq!(error, "a***@e***.com has no room");

    allow(&r, &[PIN]);
    let busy = says(crate::contract::BUSY, "", said);
    let ops = linked_in(&r, busy, Arc::new(Pool), trees(&r));
    sweep(&ops);
    let kept = waiting(&r);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].error.as_deref(), Some("a***@e***.com has no room"));
}
