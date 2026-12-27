use super::{CheckRun, Forge, ForgeError, RepoId};
use crate::machines::morning::GhIssue;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForgeCall {
    IssuesWithLabel {
        repo: String,
        label: String,
    },
    Comment {
        repo: String,
        number: i64,
        body: String,
    },
    Relabel {
        repo: String,
        number: i64,
        add: Vec<String>,
        remove: Vec<String>,
    },
    Close {
        repo: String,
        number: i64,
        comment: String,
    },
    Approve {
        repo: String,
        number: u64,
    },
    Merge {
        repo: String,
        number: u64,
        head: String,
        auto: bool,
    },
    CheckRun {
        repo: String,
        run: CheckRun,
    },
}

impl ForgeCall {
    pub fn op(&self) -> &'static str {
        match self {
            ForgeCall::IssuesWithLabel { .. } => "issues_with_label",
            ForgeCall::Comment { .. } => "comment_issue",
            ForgeCall::Relabel { .. } => "relabel_issue",
            ForgeCall::Close { .. } => "close_issue",
            ForgeCall::Approve { .. } => "approve_pull",
            ForgeCall::Merge { auto: true, .. } => "merge_pull_auto",
            ForgeCall::Merge { auto: false, .. } => "merge_pull",
            ForgeCall::CheckRun { .. } => "post_check_run",
        }
    }

    pub fn target(&self) -> String {
        match self {
            ForgeCall::IssuesWithLabel { label, .. } => label.clone(),
            ForgeCall::CheckRun { run, .. } => run.head_sha.clone(),
            ForgeCall::Comment { number, .. }
            | ForgeCall::Relabel { number, .. }
            | ForgeCall::Close { number, .. } => number.to_string(),
            ForgeCall::Approve { number, .. } | ForgeCall::Merge { number, .. } => {
                number.to_string()
            }
        }
    }
}

#[derive(Default)]
pub struct FakeForge {
    issues: Mutex<BTreeMap<(String, String), Vec<GhIssue>>>,
    failures: Mutex<BTreeMap<(String, String), ForgeError>>,
    calls: Mutex<Vec<ForgeCall>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

impl FakeForge {
    pub fn new() -> FakeForge {
        FakeForge::default()
    }

    pub fn issues(&self, repo: &str, label: &str, list: Vec<GhIssue>) -> &Self {
        lock(&self.issues).insert((repo.to_string(), label.to_string()), list);
        self
    }

    pub fn fail(&self, op: &str, target: &str, error: ForgeError) -> &Self {
        lock(&self.failures).insert((op.to_string(), target.to_string()), error);
        self
    }

    pub fn calls(&self) -> Vec<ForgeCall> {
        lock(&self.calls).clone()
    }

    fn record(&self, call: ForgeCall) -> Result<(), ForgeError> {
        let key = (call.op().to_string(), call.target());
        lock(&self.calls).push(call);
        match lock(&self.failures).get(&key) {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

impl Forge for FakeForge {
    fn issues_with_label(&self, repo: &RepoId, label: &str) -> Result<Vec<GhIssue>, ForgeError> {
        self.record(ForgeCall::IssuesWithLabel {
            repo: repo.slug(),
            label: label.to_string(),
        })?;
        Ok(lock(&self.issues)
            .get(&(repo.slug(), label.to_string()))
            .cloned()
            .unwrap_or_default())
    }

    fn comment_issue(&self, repo: &RepoId, number: i64, body: &str) -> Result<(), ForgeError> {
        self.record(ForgeCall::Comment {
            repo: repo.slug(),
            number,
            body: body.to_string(),
        })
    }

    fn relabel_issue(
        &self,
        repo: &RepoId,
        number: i64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), ForgeError> {
        self.record(ForgeCall::Relabel {
            repo: repo.slug(),
            number,
            add: words(add),
            remove: words(remove),
        })
    }

    fn close_issue(&self, repo: &RepoId, number: i64, comment: &str) -> Result<(), ForgeError> {
        self.record(ForgeCall::Close {
            repo: repo.slug(),
            number,
            comment: comment.to_string(),
        })
    }

    fn approve_pull(&self, repo: &RepoId, number: u64) -> Result<(), ForgeError> {
        self.record(ForgeCall::Approve {
            repo: repo.slug(),
            number,
        })
    }

    fn merge_pull(
        &self,
        repo: &RepoId,
        number: u64,
        head: &str,
        auto: bool,
    ) -> Result<(), ForgeError> {
        self.record(ForgeCall::Merge {
            repo: repo.slug(),
            number,
            head: head.to_string(),
            auto,
        })
    }

    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError> {
        self.record(ForgeCall::CheckRun {
            repo: repo.slug(),
            run: run.clone(),
        })
    }
}

impl FakeForge {
    pub fn check_runs(&self) -> Vec<(String, CheckRun)> {
        lock(&self.calls)
            .iter()
            .filter_map(|call| match call {
                ForgeCall::CheckRun { repo, run } => Some((repo.clone(), run.clone())),
                _ => None,
            })
            .collect()
    }
}
