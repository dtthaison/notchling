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
    RecordFull,
    RecordFailed,
    Unrecorded,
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
            LaneIssue::RecordFull => f.write_str("record_full"),
            LaneIssue::RecordFailed => f.write_str("record_failed"),
            LaneIssue::Unrecorded => f.write_str("account_unrecorded"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartAccount {
    pub pending_id: String,
    pub account_id: String,
    pub slug: String,
    pub organization: Option<String>,
    pub folder: String,
}

pub trait TurnLease: Send + Sync {
    fn home(&self) -> &Path;
    fn account_id(&self) -> &str;
    fn shared_sessions(&self) -> bool;
    fn note_child(&self, pid: u32);
    fn writes(&self, _session: &str) {}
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

    fn acquire_start(&self, _account: &StartAccount) -> Result<TurnAccount, LaneIssue> {
        Err(LaneIssue::Unavailable)
    }

    fn begin_pending_start(
        &self,
        _account: &StartAccount,
        _lane_home: Option<&Path>,
        _shared_sessions: bool,
    ) -> Result<(), LaneIssue> {
        Ok(())
    }

    fn record_start(&self, _session: &str, _account: &StartAccount) -> Result<(), LaneIssue> {
        Ok(())
    }

    fn mark_pending_failed(&self, _account: &StartAccount, _session: Option<&str>) {}

    fn clear_pending_start(&self, _pending_id: &str) {}

    fn note_unpinned(&self, _session: &str) {}

    fn history_put_off(&self, _session: &str) {}

    fn notify_started(&self) {}

    fn turn_home(&self, _session: &str) -> Option<PathBuf> {
        None
    }

    fn extra_homes(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn lane_homes(&self) -> Vec<PathBuf> {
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

    fn unchanged_message(&self) -> String {
        "history_unchanged".to_string()
    }
}

pub struct LaneGuard {
    lease: Option<Box<dyn TurnLease>>,
    staged: Option<StagedSession>,
    shared_home: Option<PathBuf>,
    session: Option<String>,
    session_lock: Option<WriterLock>,
    extra_threads: Vec<String>,
    prior_conflict: bool,
    completed: bool,
}

impl LaneGuard {
    pub fn none() -> Self {
        Self {
            lease: None,
            staged: None,
            shared_home: None,
            session: None,
            session_lock: None,
            extra_threads: Vec::new(),
            prior_conflict: false,
            completed: false,
        }
    }

    pub fn private(lease: Box<dyn TurnLease>) -> Self {
        Self {
            lease: Some(lease),
            staged: None,
            shared_home: None,
            session: None,
            session_lock: None,
            extra_threads: Vec::new(),
            prior_conflict: false,
            completed: false,
        }
    }

    pub fn set_shared_home(&mut self, home: PathBuf) {
        self.shared_home = Some(home);
    }

    pub fn home(&self) -> Option<&Path> {
        self.lease.as_deref().map(TurnLease::home)
    }

    pub fn shared_sessions(&self) -> bool {
        self.lease.as_deref().is_none_or(TurnLease::shared_sessions)
    }

    pub fn set_staged(&mut self, staged: StagedSession) {
        self.writes(&staged.session);
        self.staged = Some(staged);
    }

    pub fn writes(&self, session: &str) {
        if let Some(lease) = self.lease.as_deref().filter(|l| !l.shared_sessions()) {
            lease.writes(session);
        }
    }

    pub fn set_session(&mut self, session: String) {
        self.session = Some(session);
    }

    pub fn set_session_lock(&mut self, lock: WriterLock) {
        self.session_lock = Some(lock);
    }

    pub fn set_prior_conflict(&mut self, conflict: bool) {
        self.prior_conflict = conflict;
    }

    pub fn set_completed(&mut self, completed: bool) {
        self.completed = completed;
    }

    pub fn note_thread(&mut self, thread_id: String) {
        if thread_id.is_empty() || self.session.as_deref() == Some(thread_id.as_str()) {
            return;
        }
        if !self.extra_threads.contains(&thread_id) {
            self.extra_threads.push(thread_id);
        }
    }

    pub fn keep_fd(&self) -> Option<i32> {
        #[cfg(unix)]
        {
            self.session_lock.as_ref().map(WriterLock::as_raw_fd)
        }
        #[cfg(not(unix))]
        {
            None
        }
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
        let prior_conflict = std::mem::take(&mut self.prior_conflict);
        let completed = std::mem::take(&mut self.completed);
        let extra_threads = std::mem::take(&mut self.extra_threads);
        let mut session_lock = self.session_lock.take();
        let sync = match (self.lease.as_deref(), self.staged.take()) {
            (Some(lease), Some(staged)) => {
                let lane_home = lease.home();
                let locked = self
                    .session
                    .as_deref()
                    .is_some_and(|session| writer::locked(lane_home, session))
                    || extra_threads
                        .iter()
                        .any(|thread| writer::locked(lane_home, thread));
                if locked {
                    if let Some(lock) = session_lock.take() {
                        lock.leave_with_child();
                    }
                    SyncBack::Deferred
                } else {
                    history::sync_back_with_threads(&staged, &extra_threads)
                }
            }
            (Some(lease), None) if !lease.shared_sessions() => {
                match (self.shared_home.as_deref(), self.session.as_deref()) {
                    (Some(shared_home), Some(session)) => {
                        let lane_home = lease.home();
                        if writer::locked(lane_home, session)
                            || extra_threads
                                .iter()
                                .any(|thread| writer::locked(lane_home, thread))
                        {
                            if let Some(lock) = session_lock.take() {
                                lock.leave_with_child();
                            }
                            SyncBack::Deferred
                        } else {
                            match history::bring_home(
                                shared_home,
                                &[lane_home.to_path_buf()],
                                session,
                            ) {
                                Ok(sync) => sync,
                                Err(history::StageError::Locked) => {
                                    if let Some(lock) = session_lock.take() {
                                        lock.leave_with_child();
                                    }
                                    SyncBack::Deferred
                                }
                                Err(history::StageError::Conflict) => SyncBack::Conflict,
                                Err(_) => SyncBack::Io,
                            }
                        }
                    }
                    _ => SyncBack::Clean,
                }
            }
            _ => SyncBack::Clean,
        };
        drop(session_lock);
        if let Some(lease) = self.lease.take() {
            let _ = lease.end();
        }
        let sync = if sync == SyncBack::Unchanged && !completed {
            SyncBack::Clean
        } else {
            sync
        };
        if prior_conflict
            && matches!(
                sync,
                SyncBack::Clean | SyncBack::Updated | SyncBack::Unchanged
            )
        {
            SyncBack::Conflict
        } else {
            sync
        }
    }
}

impl Drop for LaneGuard {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
