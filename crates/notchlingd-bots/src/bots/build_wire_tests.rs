use super::*;
use crate::bots_build_fakes::BuildFakes;
use crate::bots_build_notices::FakeBuildNotices;
use crate::bots_build_ports::{
    BudgetRequest, BuildItem, ModelPick, StepReviewRequest, WriteRequest,
};
use crate::bots_commit::BotCommits;
use crate::bots_plan_session::FakePlanSession;
use crate::bots_ports::{FakeClock, Reading};
use crate::bots_review_ports::FakeDelegate;
use notchling_work::bots::commit_split::{CommitError, CommitRequest, Committed};
use notchling_work::bots::worktrees::{Worktree, WorktreeError};
use notchling_work::bots::{Detail, WorkItem};
use notchling_work::github::{FakeGitHub, Repo};
use std::sync::Mutex;

#[derive(Default)]
struct CountLimits(Mutex<Vec<String>>);

impl LimitsGate for CountLimits {
    fn reading(&self, tool: &str) -> Option<Reading> {
        self.0.lock().unwrap().push(tool.to_string());
        Some(Reading {
            usable: true,
            five_hour: Some(10.0),
            weekly: Some(20.0),
            weekly_resets_at: None,
            five_hour_resets_at: None,
        })
    }
}

#[derive(Default)]
struct CountTrees(Mutex<Vec<String>>);

impl BuildTrees for CountTrees {
    fn existing(
        &self,
        _organization: &str,
        _repo: &Repo,
        item: &str,
        _base: &str,
    ) -> Result<Worktree, WorktreeError> {
        self.0.lock().unwrap().push(item.to_string());
        Err(WorktreeError::Base)
    }
}

struct NoCommits;

impl BotCommits for NoCommits {
    fn commit(
        &self,
        _item: &str,
        _tree: &Worktree,
        _request: &CommitRequest<'_>,
    ) -> Result<Committed, CommitError> {
        Err(CommitError::Git)
    }
}

struct Graph {
    parts: Arc<BuildParts>,
    limits: Arc<CountLimits>,
    trees: Arc<CountTrees>,
    github: Arc<FakeGitHub>,
    delegate: Arc<FakeDelegate>,
    fakes: Arc<BuildFakes>,
    store: Arc<BotStore>,
    dir: tempfile::TempDir,
}

fn graph() -> Graph {
    graph_on(Arc::new(BotStore::in_memory_for_tests()))
}

fn graph_on(store: Arc<BotStore>) -> Graph {
    let dir = tempfile::tempdir().unwrap();
    let limits = Arc::new(CountLimits::default());
    let trees = Arc::new(CountTrees::default());
    let github = Arc::new(FakeGitHub::fake());
    let delegate = Arc::new(FakeDelegate::default());
    let fakes = Arc::new(BuildFakes::default());
    let parts = parts(BuildEdges {
        store: store.clone(),
        outputs: Arc::new(OutputStore::new(dir.path())),
        github: github.clone(),
        publish: fakes.clone(),
        checks: fakes.clone(),
        commits: Arc::new(NoCommits),
        trees: trees.clone(),
        session: Arc::new(FakePlanSession::new(vec![])),
        fences: Arc::new(FenceDir::new(dir.path())),
        delegate: delegate.clone(),
        limits: limits.clone(),
        usage: Arc::new(crate::bots_build_week::NoUsage),
        notices: FakeBuildNotices::new(),
        clock: FakeClock::at(1_000),
        hook_command: "hook".to_string(),
        clones: dir.path().join("clones"),
        timing: BuildTiming::default(),
    });
    Graph {
        parts,
        limits,
        trees,
        github,
        delegate,
        fakes,
        store,
        dir,
    }
}

fn item() -> BuildItem {
    BuildItem {
        organization: "org".into(),
        project: "proj".into(),
        item: "w-1".into(),
        run: Some("run-1".into()),
    }
}

fn pick(tool: &str) -> ModelPick {
    ModelPick {
        tool: tool.into(),
        model: "m".into(),
        effort: "high".into(),
    }
}

#[test]
fn the_three_flavors_are_registered_by_name() {
    let g = graph();
    let recipes = with_builders(Recipes::new(), &g.parts);
    for name in ["build_bug", "build_feature", "build_docs"] {
        assert!(recipes.get(name).is_some(), "{name}");
    }
}

#[test]
fn the_budget_port_reads_the_limits_gate() {
    let g = graph();
    let got = g
        .parts
        .budget
        .budget(BudgetRequest {
            item: item(),
            pick: pick("claude"),
            now_ms: 1,
        })
        .unwrap();
    assert_eq!(got.week_share, 0.2);
    assert_eq!(*g.limits.0.lock().unwrap(), vec!["claude".to_string()]);
}

#[test]
fn the_preflight_and_ci_ports_ask_github() {
    let g = graph();
    let seen = || {
        let t = g.github.transport();
        t.requests().len() + t.graphql_requests().len()
    };
    let item = WorkItem::new("w-1", "proj", "bug", "Fix it", 1);
    let _ = g.parts.preflight.check(&item, "owner/repo", 7);
    let after_preflight = seen();
    assert!(after_preflight >= 1);
    let _ = g.parts.ci.ci("owner/repo", &"a".repeat(40));
    assert!(seen() > after_preflight);
}

#[test]
fn the_diff_port_runs_git() {
    let g = graph();
    let err = g
        .parts
        .diffs
        .stat(g.dir.path(), "nope", "nada")
        .unwrap_err();
    assert_eq!(err.reason, "git");
}

#[test]
fn the_review_port_asks_the_delegate_for_a_reviewer() {
    let g = graph();
    let err = g
        .parts
        .review
        .review(StepReviewRequest {
            item: item(),
            base: "b".into(),
            head: "h".into(),
            diff: "d".into(),
            spec: "{}".into(),
            checks: vec![],
            writer: pick("claude"),
        })
        .unwrap_err();
    assert_eq!(err.reason, "no_pick");
    assert!(g.delegate.asked().is_empty());
}

fn wanted() -> WriteRequest {
    WriteRequest {
        item: item(),
        repo: "owner/repo".into(),
        branch: "agent/7-fix".into(),
        base: "b".into(),
        head: None,
        spec: "{}".into(),
        pick: pick("claude"),
        step: Detail::Writing,
        feedback: vec![],
        timeout_s: 1,
    }
}

#[test]
fn the_write_port_says_when_the_store_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(BotStore::open(dir.path()).unwrap());
    let file = dir.path().join(notchling_engine::store::DB_NAME);
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute_batch("ALTER TABLE work_items RENAME TO away")
        .unwrap();
    let g = graph_on(store);
    let err = g.parts.write.write(wanted()).unwrap_err();
    assert_eq!(err.reason, "store_unread");
    assert!(g.trees.0.lock().unwrap().is_empty());
}

#[test]
fn the_write_port_reaches_the_worktree_after_the_item_lookup() {
    let g = graph();
    let mut row = WorkItem::new("w-1", "proj", "bug", "Fix", 1);
    row.organization = "org".into();
    row.issue = Some(7);
    g.store.insert_item(&row).unwrap();
    let request = wanted();
    let err = g.parts.write.write(request.clone()).unwrap_err();
    assert_eq!(err.reason, "worktree");
    assert_eq!(*g.trees.0.lock().unwrap(), vec!["w-1".to_string()]);
    let mut other = request;
    other.pick = pick("agy");
    assert_eq!(
        g.parts.write.write(other).unwrap_err().reason,
        "writer_tool"
    );
}

#[test]
fn the_publish_and_checks_ports_are_the_ones_given() {
    let g = graph();
    let publish: Arc<dyn Publish> = g.fakes.clone();
    let checks: Arc<dyn Checks> = g.fakes.clone();
    assert!(Arc::ptr_eq(&g.parts.publish, &publish));
    assert!(Arc::ptr_eq(&g.parts.checks, &checks));
}
