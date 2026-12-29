use crate::limits_ops::LimitsOps;
use notchling_engine::accounts::codex::store::lane::{
    session_account, AccountIssue, LaneEnded, LaneError, LaneLease, LaneStart,
};
use notchling_engine::accounts::codex::CodexStore;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota::Detected;
use notchling_engine::delegate::quota_switch::Report;
use notchling_engine::providers::ProviderId;
use notchling_engine::tools::codex::turn_lane::{LaneIssue, TurnAccount, TurnLanes, TurnLease};
use notchling_engine::transcript::util::now_secs;
use notchling_locale::chat;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

pub fn issue_message(issue: LaneIssue) -> String {
    match issue {
        LaneIssue::Busy => chat::codex_account_busy(),
        LaneIssue::StoreBusy => chat::codex_account_unavailable(),
        LaneIssue::OpenElsewhere => chat::codex_open_elsewhere(),
        LaneIssue::SignedOut => chat::codex_account_signed_out(),
        LaneIssue::Removed => chat::codex_account_removed(),
        LaneIssue::Unsupported => chat::codex_account_unsupported(),
        LaneIssue::Unavailable => chat::codex_account_unavailable(),
        LaneIssue::HistoryConflict => chat::codex_history_conflict(),
    }
    .to_string()
}

pub struct StoreLanes {
    store: Arc<CodexStore>,
    data_dir: PathBuf,
    ids: AccountIds,
    limits: Weak<LimitsOps>,
    clock: Clock,
}

impl StoreLanes {
    pub fn new(store: Arc<CodexStore>, data_dir: PathBuf, limits: &Arc<LimitsOps>) -> Self {
        Self::with_clock(store, data_dir, limits, Arc::new(now_secs))
    }

    pub fn with_clock(
        store: Arc<CodexStore>,
        data_dir: PathBuf,
        limits: &Arc<LimitsOps>,
        clock: Clock,
    ) -> Self {
        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Self {
            store,
            data_dir,
            ids,
            limits: Arc::downgrade(limits),
            clock,
        }
    }
}

struct StoreLease {
    store: Arc<CodexStore>,
    limits: Weak<LimitsOps>,
    clock: Clock,
    account_id: String,
    home: PathBuf,
    shared_sessions: bool,
    lease: Option<LaneLease>,
}

impl Drop for StoreLease {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            let _ = self.store.end_turn(lease);
        }
    }
}

impl TurnLease for StoreLease {
    fn home(&self) -> &Path {
        &self.home
    }

    fn account_id(&self) -> &str {
        &self.account_id
    }

    fn shared_sessions(&self) -> bool {
        self.shared_sessions
    }

    fn note_child(&self, pid: u32) {
        if let Some(lease) = &self.lease {
            let _ = self.store.note_lane_child_auto(lease, pid);
        }
    }

    fn end(mut self: Box<Self>) -> bool {
        let Some(lease) = self.lease.take() else {
            return false;
        };
        matches!(
            self.store.end_turn(lease),
            Ok(LaneEnded::Cleaned { .. } | LaneEnded::StillInUse { .. })
        )
    }

    fn record_limit(&self, model: Option<&str>, hit: Detected) {
        let Some(limits) = self.limits.upgrade() else {
            return;
        };
        limits.record_hit(
            Tool::Codex,
            Report {
                account: self.account_id.clone(),
                model: model.map(String::from),
                hit,
            },
            (self.clock)(),
        );
    }
}

impl TurnLanes for StoreLanes {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue> {
        let Some(account_id) =
            session_account(&self.data_dir, session).map_err(|err| match err {
                LaneError::StoreBusy => LaneIssue::StoreBusy,
                _ => LaneIssue::Unavailable,
            })?
        else {
            return Ok(TurnAccount::Default);
        };
        let slug = self
            .ids
            .id(ProviderId::CODEX, &account_id)
            .ok_or(LaneIssue::Unavailable)?;
        match self.store.begin_turn(&account_id, &slug) {
            Ok(LaneStart::Shared { .. }) => Ok(TurnAccount::Active),
            Ok(LaneStart::Fallback { .. }) => Err(LaneIssue::Unsupported),
            Ok(LaneStart::Private(lease)) => {
                let home = lease.home().to_path_buf();
                let shared_sessions = lease.shared_sessions();
                Ok(TurnAccount::Private(Box::new(StoreLease {
                    store: self.store.clone(),
                    limits: self.limits.clone(),
                    clock: self.clock.clone(),
                    account_id,
                    home,
                    shared_sessions,
                    lease: Some(lease),
                })))
            }
            Err(LaneError::Busy) => Err(LaneIssue::Busy),
            Err(LaneError::StoreBusy) => Err(LaneIssue::StoreBusy),
            Err(LaneError::Unsupported) => Err(LaneIssue::Unsupported),
            Err(LaneError::Files) => Err(match self.store.classify_file_error(&account_id) {
                AccountIssue::Removed => LaneIssue::Removed,
                AccountIssue::SignedOut => LaneIssue::SignedOut,
                AccountIssue::Unavailable => LaneIssue::Unavailable,
            }),
            Err(
                LaneError::Lock
                | LaneError::Unsaved
                | LaneError::Full
                | LaneError::Unavailable
                | LaneError::InvalidInput,
            ) => Err(LaneIssue::Unavailable),
        }
    }

    fn extra_homes(&self) -> Vec<PathBuf> {
        self.store.seat_homes()
    }

    fn lane_homes(&self) -> Vec<PathBuf> {
        self.store.lane_homes()
    }

    fn issue_message(&self, issue: LaneIssue) -> String {
        issue_message(issue)
    }

    fn conflict_message(&self) -> String {
        chat::codex_history_conflict().to_string()
    }

    fn pending_message(&self) -> String {
        chat::codex_history_pending().to_string()
    }

    fn unchanged_message(&self) -> String {
        chat::codex_history_unchanged().to_string()
    }
}
