use super::history::{self, StagedSession, SyncBack};
use super::writer::{self, WriterLock};
use crate::delegate::quota::Detected;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneIssue {
    Busy,
    StoreBusy,
    OpenElsewhere,
    SignedOut,
    Removed,
    Unsupported,
    Unavailable,
    HistoryConflict,
}

impl std::fmt::Display for LaneIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LaneIssue::Busy => f.write_str("account_busy"),
            LaneIssue::StoreBusy => f.write_str("account_store_busy"),
            LaneIssue::OpenElsewhere => f.write_str("open_elsewhere"),
            LaneIssue::SignedOut => f.write_str("account_signed_out"),
            LaneIssue::Removed => f.write_str("account_removed"),
            LaneIssue::Unsupported => f.write_str("account_unsupported"),
            LaneIssue::Unavailable => f.write_str("account_unavailable"),
            LaneIssue::HistoryConflict => f.write_str("history_conflict"),
        }
    }
}

pub trait TurnLease: Send + Sync {
    fn home(&self) -> &Path;
    fn account_id(&self) -> &str;
    fn shared_sessions(&self) -> bool;
    fn note_child(&self, pid: u32);
    fn end(self: Box<Self>) -> bool;
    fn record_limit(&self, model: Option<&str>, hit: Detected);
}

pub enum TurnAccount {
    Default,
    Active,
    Private(Box<dyn TurnLease>),
}

pub trait TurnLanes: Send + Sync {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue>;

    fn extra_homes(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn issue_message(&self, issue: LaneIssue) -> String {
        issue.to_string()
    }

    fn conflict_message(&self) -> String {
        LaneIssue::HistoryConflict.to_string()
    }

    fn pending_message(&self) -> String {
        "history_pending".to_string()
    }
}

pub struct LaneGuard {
    lease: Option<Box<dyn TurnLease>>,
    staged: Option<StagedSession>,
    session: Option<String>,
    session_lock: Option<WriterLock>,
}

impl LaneGuard {
    pub fn none() -> Self {
        Self {
            lease: None,
            staged: None,
            session: None,
            session_lock: None,
        }
    }

    pub fn private(lease: Box<dyn TurnLease>) -> Self {
        Self {
            lease: Some(lease),
            staged: None,
            session: None,
            session_lock: None,
        }
    }

    pub fn home(&self) -> Option<&Path> {
        self.lease.as_deref().map(TurnLease::home)
    }

    pub fn shared_sessions(&self) -> bool {
        self.lease.as_deref().is_none_or(TurnLease::shared_sessions)
    }

    pub fn set_staged(&mut self, staged: StagedSession) {
        self.staged = Some(staged);
    }

    pub fn set_session(&mut self, session: String) {
        self.session = Some(session);
    }

    pub fn set_session_lock(&mut self, lock: WriterLock) {
        self.session_lock = Some(lock);
    }

    pub fn note_child(&self, pid: u32) {
        if let Some(lease) = &self.lease {
            lease.note_child(pid);
        }
    }

    pub fn record_limit(&self, model: Option<&str>, hit: Detected) {
        if let Some(lease) = &self.lease {
            lease.record_limit(model, hit);
        }
    }

    pub fn finish(&mut self) -> SyncBack {
        let _session_lock = self.session_lock.take();
        let Some(lease) = self.lease.take() else {
            return SyncBack::Clean;
        };
        let lane_home = lease.home().to_path_buf();
        let safe_to_sync = lease.end();
        match self.staged.take() {
            None => SyncBack::Clean,
            Some(_) if !safe_to_sync => SyncBack::Deferred,
            Some(_)
                if self
                    .session
                    .as_deref()
                    .is_some_and(|session| writer::locked(&lane_home, session)) =>
            {
                SyncBack::Deferred
            }
            Some(staged) => history::sync_back(&staged),
        }
    }
}

impl Drop for LaneGuard {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
