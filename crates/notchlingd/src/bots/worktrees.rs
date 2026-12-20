use crate::bots_loop::Sweep;
use notchling_engine::bots::commit_split::{CommitError, CommitRequest, Committed};
use notchling_engine::bots::worktrees::{Worktree, WorktreeError, Worktrees};
use notchling_engine::bots::BotStore;
use notchling_engine::control::RealLauncher;
use notchling_engine::github::Repo;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SWEEP_BUDGET: Duration = Duration::from_secs(2);

pub trait PlanWorktrees: Send + Sync {
    fn prepare(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: Option<&str>,
        record: &dyn Fn(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError>;

    fn tracked(&self, tree: &Worktree) -> Option<Vec<String>>;
}

pub struct BotWorktrees {
    trees: Worktrees,
    busy: Mutex<HashSet<String>>,
}

impl BotWorktrees {
    pub fn new(data: &Path) -> Self {
        Self {
            trees: Worktrees::new(
                data,
                Arc::new(RealLauncher::with_claude(Default::default())),
            ),
            busy: Mutex::new(HashSet::new()),
        }
    }

    pub fn commit(
        &self,
        item: &str,
        tree: &Worktree,
        request: &CommitRequest<'_>,
    ) -> Result<Committed, CommitError> {
        let _reservation = self.reserve(item).ok_or(CommitError::Git)?;
        self.trees.commit(tree, request)
    }

    pub fn existing(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: &str,
    ) -> Result<Worktree, WorktreeError> {
        self.trees.existing(organization, repo, item, base)
    }

    fn reserve<'a>(&'a self, item: &'a str) -> Option<Reservation<'a>> {
        let mut busy = self.busy.lock().ok()?;
        busy.insert(item.to_owned()).then(|| Reservation {
            item,
            busy: &self.busy,
        })
    }
}

struct Reservation<'a> {
    item: &'a str,
    busy: &'a Mutex<HashSet<String>>,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.busy.lock() {
            busy.remove(self.item);
        }
    }
}

impl PlanWorktrees for BotWorktrees {
    fn prepare(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: Option<&str>,
        record: &dyn Fn(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError> {
        let _reservation = self.reserve(item).ok_or(WorktreeError::Checkout)?;
        self.trees.prepare(organization, repo, item, base, record)
    }

    fn tracked(&self, tree: &Worktree) -> Option<Vec<String>> {
        self.trees.tracked(tree)
    }
}

pub struct WorktreeSweep {
    pub trees: Arc<BotWorktrees>,
    pub store: Arc<BotStore>,
}

impl Sweep for WorktreeSweep {
    fn sweep(&self, now_ms: i64) {
        let Ok(retired) = self.store.retired_worktrees(now_ms) else {
            return;
        };
        let deadline = Instant::now() + SWEEP_BUDGET;
        for tree in retired {
            if Instant::now() >= deadline {
                break;
            }
            let Some(_reservation) = self.trees.reserve(&tree.item) else {
                continue;
            };
            if self
                .store
                .worktree_is_retired(&tree, now_ms)
                .is_ok_and(|retired| retired)
                && self
                    .trees
                    .trees
                    .remove(&tree.organization, &tree.item, Path::new(&tree.root))
                    .is_ok()
            {
                let _ = self.store.clear_worktree(&tree);
            }
        }
    }
}
