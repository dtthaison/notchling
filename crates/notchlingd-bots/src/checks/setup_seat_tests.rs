use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue::SetupQueue;
use super::setup_queue_tests::{allow, git, mark_started, real_rig, rig_of, row};
use super::setup_room_tests::{linked, linked_in, says, sweep, waiting, waits_behind};
use crate::checks_mistakes_build::{AddError, GitWorktrees, Worktrees, WORKTREES};
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::{to_json, Outcome};
use notchling_work::checks::files::Files;
use notchling_work::checks::upgrades::{branch_for, job, JobState};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

const FMT: &str = "rust.rustfmt";
const FULL: &str = "every account is full";

fn refusal() -> String {
    let mut refused = Outcome::new(Tool::Codex);
    refused.error = Some(FULL.into());
    refused.code = Some("no_room".into());
    to_json(&refused)
}

fn worktrees(r: &Rig) -> usize {
    std::fs::read_dir(r.data.join(WORKTREES)).map_or(0, |found| found.count())
}

#[test]
fn an_older_builder_is_not_taken_for_the_queued_start() {
    for (tag, branch, runs) in [
        ("none", None, 1),
        ("other", Some("agent/another-try".to_string()), 1),
        ("own", Some(branch_for(FMT)), 0),
    ] {
        let builder = FakeBuilder::new(0, Gate::open());
        let r = rig_of(&format!("old-builder-{tag}"), &builder, false);
        allow(&r, &[FMT]);
        r.clock.fetch_add(60_000, Ordering::SeqCst);
        let ops = linked(&r, says(1, &refusal(), ""), Arc::new(Pool));
        ops.start_job(&r.path(), job(FMT).unwrap(), None)
            .expect("a direct start");
        let launcher = ops.mistakes.launcher.as_ref().unwrap();
        assert!(launcher.wait(std::time::Duration::from_secs(15)));
        let old = row(&r, FMT);
        assert_eq!(old.state, JobState::Failed);
        let old = old.builder.unwrap();
        assert_eq!(old.branch, branch_for(FMT));
        assert!(old.started_ms > waiting(&r)[0].queued_ms);

        mark_started(&r);
        if let Some(branch) = &branch {
            let queue = SetupQueue::new(&r.data);
            queue.set_branch(&r.path(), FMT, branch).unwrap();
        }
        let ops = linked(&r, builder.clone(), Arc::new(Pool));
        sweep(&ops);
        assert_eq!(builder.jobs().len(), runs, "{tag}: the yes was dropped");
        assert!(waiting(&r).is_empty(), "{tag}");
    }
}

struct LooksChanged;

impl Worktrees for LooksChanged {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        GitWorktrees.add(project, branch, folder, base)?;
        std::fs::write(folder.join("art.txt"), "one\n").map_err(|e| e.to_string())?;
        Ok(())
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

    fn remove(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        GitWorktrees.remove(project, branch, folder)
    }

    fn discard(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        GitWorktrees.discard(project, branch, folder)
    }

    fn branch_exists(&self, project: &Path, branch: &str) -> bool {
        GitWorktrees.branch_exists(project, branch)
    }

    fn holds_work(&self, project: &Path, branch: &str, folder: &Path) -> bool {
        GitWorktrees.holds_work(project, branch, folder)
    }
}

const ART: (&str, &str) = ("art.txt", "one\r\n");

#[test]
fn a_refused_try_leaves_no_folder_where_a_checkout_looks_changed() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("looks-changed", &[ART], &builder, false);
    allow(&r, &[FMT]);
    let trees = Arc::new(LooksChanged);
    let ops = linked_in(&r, says(1, &refusal(), ""), Arc::new(Pool), trees.clone());
    for _ in 0..2 {
        r.clock.fetch_add(60_000, Ordering::SeqCst);
        sweep(&ops);
        waits_behind(&r, &[FMT], FULL);
        assert_eq!(worktrees(&r), 0, "the refused try left its folder");
        assert!(!trees.branch_exists(&r.project, &branch_for(FMT)));
    }
}

struct CommitsThenRefuses;

impl DelegateRunner for CommitsThenRefuses {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let at = args.iter().position(|a| a == "--folder").unwrap();
        let folder = PathBuf::from(&args[at + 1]);
        git(&folder, &["commit", "-q", "--allow-empty", "-m", "work"]);
        (1, refusal(), String::new())
    }
}

#[test]
fn a_refused_try_whose_head_moved_keeps_its_folder() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = real_rig("head-moved", &[ART], &builder, false);
    allow(&r, &[FMT]);
    let trees = Arc::new(LooksChanged);
    let ops = linked_in(
        &r,
        Arc::new(CommitsThenRefuses),
        Arc::new(Pool),
        trees.clone(),
    );
    sweep(&ops);
    waits_behind(&r, &[FMT], FULL);
    assert_eq!(worktrees(&r), 1);
    assert!(trees.branch_exists(&r.project, &branch_for(FMT)));
}
