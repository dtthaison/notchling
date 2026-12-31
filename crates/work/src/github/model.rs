use super::types::Untrusted;

pub const MAX_DIFF: usize = 200_000;
pub const MAX_REVIEW_DIFF: usize = 3_000_000;
pub const MAX_FAILING: usize = 20;
pub const NAME_CUT: usize = 100;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pull {
    pub number: u64,
    pub head_sha: String,
    pub head_ref: String,
    pub head_repo: Option<String>,
    pub base_ref: String,
    pub author: String,
    pub association: String,
    pub is_draft: bool,
    pub closed: bool,
    pub merged: bool,
    pub labels: Vec<String>,
    pub updated_at: String,
    pub title_hash: String,
    pub title: Untrusted,
    pub body: Untrusted,
}

impl Pull {
    pub fn has_label(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Branch {
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PullFile {
    pub path: String,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Issue {
    pub number: u64,
    pub is_pull_request: bool,
    pub state: String,
    pub author: String,
    pub association: String,
    pub labels: Vec<String>,
    pub updated_at: String,
    pub title_hash: String,
    pub body_hash: String,
    pub title: Untrusted,
    pub body: Untrusted,
}

impl Issue {
    pub fn has_label(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Diff {
    pub text: Untrusted,
    pub truncated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunState {
    Passed,
    Failed,
    Pending,
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct CheckSummary {
    pub total: u64,
    pub passed: u64,
    pub failed: u64,
    pub pending: u64,
    pub failing: Vec<String>,
    pub truncated: bool,
    pub approval_pending: u64,
    pub gate: u64,
    pub runs: Vec<(String, RunState)>,
}

impl CheckSummary {
    pub fn all_green(&self) -> bool {
        self.total > 0 && self.failed == 0 && self.pending == 0 && !self.truncated
    }

    pub fn green_besides_approval(&self) -> bool {
        self.total > self.approval_pending
            && self.failed == 0
            && self.pending == self.approval_pending
            && !self.truncated
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TimelineEvent {
    pub event: String,
    pub label: Option<String>,
    pub actor: Option<String>,
    pub created_at: Option<String>,
    pub app_id: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TimelinePage {
    pub count: usize,
    pub events: Vec<TimelineEvent>,
    pub last: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EditHistory {
    pub last: Option<u64>,
    pub times: Vec<u64>,
    pub more: bool,
}
