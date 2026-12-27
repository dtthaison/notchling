pub mod check_run;
pub mod error;
pub mod fake;
pub mod github;
pub mod links;
pub mod permission;
pub mod repo_id;

#[cfg(test)]
mod tests_check_run;
#[cfg(test)]
mod tests_error;
#[cfg(test)]
mod tests_fake;
#[cfg(test)]
mod tests_github;
#[cfg(test)]
mod tests_permission;
#[cfg(test)]
mod tests_repo_id;

pub use check_run::{CheckRun, Conclusion};
pub use error::{ForgeError, ForgeErrorKind};
pub use fake::{FakeForge, ForgeCall};
pub use repo_id::RepoId;

use crate::machines::morning::GhIssue;
use crate::machines::runner::Runner;
use std::sync::Arc;

pub const ISSUE_LIST_LIMIT: u32 = 100;

pub trait Forge: Send + Sync {
    fn issues_with_label(&self, repo: &RepoId, label: &str) -> Result<Vec<GhIssue>, ForgeError>;
    fn comment_issue(&self, repo: &RepoId, number: i64, body: &str) -> Result<(), ForgeError>;
    fn relabel_issue(
        &self,
        repo: &RepoId,
        number: i64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), ForgeError>;
    fn close_issue(&self, repo: &RepoId, number: i64, comment: &str) -> Result<(), ForgeError>;
    fn approve_pull(&self, repo: &RepoId, number: u64) -> Result<(), ForgeError>;
    fn merge_pull(
        &self,
        repo: &RepoId,
        number: u64,
        head: &str,
        auto: bool,
    ) -> Result<(), ForgeError>;
    fn merge_pull_by_user(
        &self,
        repo: &RepoId,
        number: u64,
        head: &str,
        auto: bool,
    ) -> Result<(), ForgeError> {
        self.merge_pull(repo, number, head, auto)
    }
    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError>;
}

pub fn over_runner<'a>(runner: &'a dyn Runner, cli: &str, secs: u64) -> github::CliForge<'a> {
    github::CliForge::new(runner, cli, secs)
}

pub fn default_over_runner(runner: &dyn Runner, secs: u64) -> github::CliForge<'_> {
    github::CliForge::new(runner, &github::cli_path(), secs)
}

pub fn shared_over_runner(runner: Arc<dyn Runner>, secs: u64) -> github::CliForge<'static> {
    github::CliForge::shared(runner, &github::cli_path(), secs)
}
