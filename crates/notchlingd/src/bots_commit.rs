use crate::bots_worktrees::BotWorktrees;
use notchling_engine::bots::commit_split::{CommitError, CommitRequest, Committed};
use notchling_engine::bots::worktrees::Worktree;
use notchling_engine::bots::BotStore;
use std::sync::Arc;

pub trait BotCommits: Send + Sync {
    fn commit(
        &self,
        item: &str,
        tree: &Worktree,
        request: &CommitRequest<'_>,
    ) -> Result<Committed, CommitError>;
}

pub struct RealCommits {
    pub trees: Arc<BotWorktrees>,
    pub store: Arc<BotStore>,
}

impl BotCommits for RealCommits {
    fn commit(
        &self,
        item: &str,
        tree: &Worktree,
        request: &CommitRequest<'_>,
    ) -> Result<Committed, CommitError> {
        let done = self.trees.commit(item, tree, request)?;
        let runs = u32::from(!done.commits.is_empty());
        match self
            .store
            .record_commits(item, request.branch, &done.head, runs)
        {
            Ok(true) => Ok(done),
            _ => Err(CommitError::Git),
        }
    }
}

#[cfg(test)]
#[path = "bots_commit_tests.rs"]
mod tests;
