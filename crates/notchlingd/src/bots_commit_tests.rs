use super::{BotCommits, RealCommits};
use crate::bots_worktrees::BotWorktrees;
use notchling_engine::bots::commit_split::{Author, CommitError, CommitRequest};
use notchling_engine::bots::proof::CommitRole;
use notchling_engine::bots::worktrees::Worktree;
use notchling_engine::bots::BotStore;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn commit_port_refuses_a_branch_that_is_not_an_agent_branch_before_touching_git() {
    let data = std::env::temp_dir().join(format!("nl-bc-{}", std::process::id()));
    let port = RealCommits {
        trees: Arc::new(BotWorktrees::new(&data)),
        store: Arc::new(BotStore::in_memory_for_tests()),
    };
    let tree = Worktree {
        clone: PathBuf::new(),
        root: data.join("none"),
        base: "1".repeat(40),
    };
    let author = Author {
        name: "bot".into(),
        email: "bot@example.invalid".into(),
    };
    let request = CommitRequest {
        branch: "main",
        issue: 1,
        title: "t",
        model: "m",
        author: &author,
        fix_role: CommitRole::Fix,
        zones: None,
        named: &[],
    };
    assert_eq!(
        port.commit("w-1", &tree, &request),
        Err(CommitError::Branch)
    );
    assert!(!data.exists());
}
