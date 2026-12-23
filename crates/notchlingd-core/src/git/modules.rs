#[path = "args.rs"]
pub mod git_args;
#[cfg(all(test, unix))]
#[path = "args_tests.rs"]
pub(crate) mod git_args_tests;
#[path = "branch_list.rs"]
pub mod git_branch_list;
#[path = "cache.rs"]
pub mod git_cache;
#[cfg(test)]
#[path = "cache_tests.rs"]
pub(crate) mod git_cache_tests;
#[path = "ops.rs"]
pub mod git_ops;
#[cfg(all(test, unix))]
#[path = "ops_allowlist_tests.rs"]
pub(crate) mod git_ops_allowlist_tests;
#[cfg(all(test, unix))]
#[path = "ops_branch_list_tests.rs"]
pub(crate) mod git_ops_branch_list_tests;
#[cfg(test)]
#[path = "ops_branch_tests.rs"]
pub(crate) mod git_ops_branch_tests;
#[cfg(all(test, unix))]
#[path = "ops_targets_tests.rs"]
pub(crate) mod git_ops_targets_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
pub(crate) mod git_ops_tests;
#[cfg(all(test, unix))]
#[path = "ops_worktrees_tests.rs"]
pub(crate) mod git_ops_worktrees_tests;
#[path = "targets.rs"]
pub mod git_targets;
#[cfg(all(any(test, feature = "testkit"), unix))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "testkit.rs"]
pub mod git_testkit;
#[path = "view.rs"]
pub mod git_view;
#[path = "work_reads.rs"]
pub mod git_work_reads;
#[path = "worktrees.rs"]
pub mod git_worktrees;
