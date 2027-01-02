use crate::bots_recipe::CancelToken;
use std::path::PathBuf;

pub use notchling_engine::consent::BotModelPick as ModelPick;
use notchling_work::bots::machine::{Detail, State};
pub use notchling_work::bots::proof::{
    CheckKind, CheckLock, CheckResult, CheckStep, CheckTest, CheckV1, ProgressV1, ProofV1,
    ResultV1, TestKind,
};
use notchling_work::bots::proof::{FindingCounts, ProofCheck, ProofCommit, ReviewVerdict};

pub const LOST_CHECK_RETRIES: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildItem {
    pub organization: String,
    pub project: String,
    pub item: String,
    pub run: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildFailure {
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PublishRequest {
    pub item: BuildItem,
    pub repo: String,
    pub state: State,
    pub attempt: u32,
    pub step: Detail,
    pub ordinal: Option<u32>,
    pub action: PublishAction,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PublishAction {
    Push {
        clone: PathBuf,
        branch: String,
        sha: String,
    },
    DraftPr {
        branch: String,
        title: String,
        proof: Box<ProofV1>,
    },
    Ready {
        number: u64,
    },
    Issue {
        title: String,
        body: String,
    },
    Child {
        parent: u64,
        title: String,
        body: String,
    },
    Label {
        number: u64,
        label: String,
    },
    Unlabel {
        number: u64,
        label: String,
    },
    Comment {
        number: u64,
        body: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishResult {
    pub sha: Option<String>,
    pub number: Option<u64>,
    pub url: Option<String>,
}

pub type Still<'a> = &'a dyn Fn() -> Result<(), &'static str>;

pub trait Publish: Send + Sync {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure>;

    fn publish_while(
        &self,
        request: PublishRequest,
        still: Still<'_>,
    ) -> Result<PublishResult, BuildFailure> {
        still().map_err(|reason| BuildFailure { reason })?;
        self.publish(request)
    }

    fn secret_found(&self, _item: &str) -> Option<String> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRequest {
    pub item: BuildItem,
    pub repo: String,
    pub clone: PathBuf,
    pub attempt: u32,
    pub manifest: CheckV1,
    pub only: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Short {
    Disk,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChecksResult {
    Completed {
        node: String,
        result: ResultV1,
        outputs: Vec<String>,
    },
    Lost,
    NoMachine,
    Short(Short),
}

pub trait Checks: Send + Sync {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure>;

    fn check_until(
        &self,
        request: CheckRequest,
        cancel: &crate::bots_recipe::CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        if cancel.is_cancelled() {
            return Ok(ChecksResult::Lost);
        }
        self.check(request)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteRequest {
    pub item: BuildItem,
    pub repo: String,
    pub branch: String,
    pub base: String,
    pub head: Option<String>,
    pub spec: String,
    pub pick: ModelPick,
    pub step: Detail,
    pub feedback: Vec<String>,
    pub timeout_s: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteResult {
    pub worktree: PathBuf,
    pub head: String,
    pub commits: Vec<ProofCommit>,
    pub test: Option<CheckTest>,
    pub summary: Option<String>,
}

pub struct WriteCtl<'a> {
    pub cancel: &'a CancelToken,
    pub bind: &'a dyn Fn(&str, &str, Option<u32>) -> bool,
    pub refused: &'a dyn Fn(String),
}

pub trait Write: Send + Sync {
    fn write(&self, request: WriteRequest) -> Result<WriteResult, BuildFailure>;

    fn write_run(
        &self,
        request: WriteRequest,
        _ctl: &WriteCtl<'_>,
    ) -> Result<WriteResult, BuildFailure> {
        self.write(request)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReviewRequest {
    pub item: BuildItem,
    pub base: String,
    pub head: String,
    pub diff: String,
    pub spec: String,
    pub checks: Vec<ProofCheck>,
    pub writer: ModelPick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReviewResult {
    pub pick: ModelPick,
    pub verdict: ReviewVerdict,
    pub findings: FindingCounts,
    pub output: Option<String>,
    pub notes: Vec<String>,
}

pub trait StepReview: Send + Sync {
    fn review(&self, request: StepReviewRequest) -> Result<StepReviewResult, BuildFailure>;

    fn review_run(
        &self,
        request: StepReviewRequest,
        _cancel: &CancelToken,
    ) -> Result<StepReviewResult, BuildFailure> {
        self.review(request)
    }

    fn held(&self, _writer: &ModelPick) -> Option<String> {
        None
    }

    fn handed_over(&self, _item: &BuildItem) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetRequest {
    pub item: BuildItem,
    pub pick: ModelPick,
    pub now_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BudgetResult {
    pub five_hour_share: f64,
    pub week_share: f64,
    pub bot_week_share: f64,
    pub resets_at: Option<i64>,
}

pub trait Budget: Send + Sync {
    fn budget(&self, request: BudgetRequest) -> Result<BudgetResult, BuildFailure>;
}
