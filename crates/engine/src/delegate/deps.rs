use crate::tools::acp::Spawner as AcpSpawner;
use crate::tools::codex::process::ToolSpawner;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeTarget {
    pub account: String,
    pub email: String,
    pub masked: bool,
    pub config_dir: Option<String>,
    pub job: String,
    pub reason: Option<String>,
}

impl ClaudeTarget {
    pub fn named(&self) -> String {
        if self.masked {
            self.account.clone()
        } else {
            self.email.clone()
        }
    }

    pub fn label(&self) -> Option<String> {
        self.masked.then(|| self.email.clone())
    }
}

pub type ClaudeDone = Arc<dyn Fn(&ClaudeTarget, &super::outcome::Outcome) + Send + Sync>;

pub type AgyReading = Arc<dyn Fn(std::time::Duration) + Send + Sync>;

pub type OutcomeSeen = Arc<dyn Fn(&super::outcome::Outcome) + Send + Sync>;

pub type ClaudeStarted = Arc<dyn Fn(&ClaudeTarget, u32) -> bool + Send + Sync>;

pub type Capture = Arc<dyn Fn(&Path, &[&str]) -> Option<String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    pub by: Option<String>,
    pub findings: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Green,
    Approved(String),
    Failed(String),
    Skipped(String),
    Changes(Reviewed),
}

pub type EndChecks = Arc<dyn Fn(&Path, Duration, &AtomicBool) -> Option<Ended> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateAsk {
    pub since: Option<String>,
    pub not_by: Vec<String>,
}

pub type Escalated = Arc<dyn Fn(&Path, &super::outcome::ReviewNote) + Send + Sync>;

pub type ReviewGate =
    Arc<dyn Fn(&Path, &GateAsk, Duration, &AtomicBool) -> Option<Ended> + Send + Sync>;

pub type FolderState = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub struct ReviewLoop {
    pub gate: ReviewGate,
    pub state: FolderState,
}

#[derive(Clone)]
pub struct Deps {
    pub codex_binary: Option<PathBuf>,
    pub codex: Arc<dyn ToolSpawner>,
    pub codex_home: PathBuf,
    pub codex_media_root: PathBuf,
    pub path: String,
    pub network: bool,
    pub continue_after_network: bool,
    pub network_waits: &'static [Duration],
    pub heard: Option<Arc<dyn Fn() + Send + Sync>>,
    pub catalog_file: Option<PathBuf>,

    pub notchling_binary: PathBuf,
    pub agy_binary: Option<String>,
    pub agy: Arc<dyn AcpSpawner>,
    pub agy_media_root: PathBuf,
    pub agy_reading: Option<AgyReading>,
    pub agy_home: Option<PathBuf>,
    pub outcome_seen: Option<OutcomeSeen>,

    pub claude_binary: Option<PathBuf>,
    pub claude: Arc<dyn ToolSpawner>,
    pub claude_target: Option<ClaudeTarget>,
    pub claude_done: Option<ClaudeDone>,
    pub claude_started: Option<ClaudeStarted>,

    pub capture: Capture,
    pub depth: u32,
    pub stop: Arc<AtomicBool>,
    pub cancel_grace: Duration,
    pub agy_trust: Option<super::agy_trust::Files>,
    pub recorder: Option<Arc<super::record::Recorder>>,
    pub terminate_after: Duration,
    pub quota: Option<super::quota::Source>,
    pub quota_switch: Option<Arc<dyn super::quota_switch::QuotaSwitch>>,
    pub pool: Option<Arc<dyn super::pool::Pool>>,
    pub plans: Option<super::plan_use::Plans>,
    pub meter: Option<Arc<super::plan_use::Meter>>,
    pub reply_limits: bool,
    pub tools_off: bool,
    pub confine: bool,
    pub clean: bool,
    pub end_checks: Option<EndChecks>,
    pub review_loop: Option<ReviewLoop>,
    pub escalated: Option<Escalated>,
    pub seat_shell: PathBuf,
    pub new_choice: bool,
    pub caller_tool: Option<super::options::Tool>,
    pub asked: super::role_models::Asked,
    pub turn: Option<Arc<std::fs::File>>,
    pub until: Option<std::time::Instant>,
}

impl Deps {
    pub fn codex_snapshot(&self) -> Option<PathBuf> {
        self.catalog_file
            .as_ref()
            .map(|f| f.with_file_name(crate::tools::codex::models::SNAPSHOT))
    }

    pub fn settings_file(&self) -> Option<PathBuf> {
        self.catalog_file
            .as_ref()
            .map(|f| f.with_file_name("settings.json"))
    }

    pub const CANCEL_GRACE: Duration = Duration::from_secs(2);
    pub const TERMINATE_AFTER: Duration = Duration::from_secs(5);
}
