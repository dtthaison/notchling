use super::super::history::{self, StageError, SyncBack};
use super::super::turn_lane::{LaneGuard, LaneIssue, StartAccount, TurnAccount, TurnLanes};
use super::super::writer::{self, LockError};
use super::{Announce, CodexRuns, Handed, Inner, Request, SendError, TurnEvent, GAVE_UP};
use crate::tools::codex::process::ToolProcess;
use std::sync::{Arc, Weak};

pub struct RunFolders(Weak<Inner>);

impl RunFolders {
    pub fn of(&self, session: &str) -> Option<String> {
        let inner = self.0.upgrade()?;
        let state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.running.get(session).map(|live| live.folder.clone())
    }
}

impl CodexRuns {
    pub fn folders(&self) -> RunFolders {
        RunFolders(Arc::downgrade(&self.inner))
    }

    fn recover_lane_files(
        &self,
        lanes: &dyn TurnLanes,
        session: &str,
        guard: &mut LaneGuard,
    ) -> Result<(), SendError> {
        let Some(shared_home) = self.inner.home.get() else {
            return Ok(());
        };
        let homes = lanes.lane_homes();
        if homes.is_empty() {
            return Ok(());
        }
        match history::bring_home(shared_home, &homes, session) {
            Ok(SyncBack::Conflict) => {
                guard.set_prior_conflict(true);
                Ok(())
            }
            Ok(SyncBack::Deferred) | Err(StageError::Locked) => {
                Err(SendError::Account(LaneIssue::OpenElsewhere))
            }
            Ok(SyncBack::Io) | Err(_) => Err(SendError::Account(LaneIssue::Unavailable)),
            Ok(_) => Ok(()),
        }
    }

    pub(super) fn acquire_lane(&self, session: Option<&str>) -> Result<LaneGuard, SendError> {
        let (Some(session), Some(lanes)) = (session, self.inner.lanes.get()) else {
            return Ok(LaneGuard::none());
        };
        match lanes.acquire(session) {
            Ok(TurnAccount::Default | TurnAccount::Active) => {
                let mut guard = LaneGuard::none();
                self.recover_lane_files(lanes.as_ref(), session, &mut guard)?;
                Ok(guard)
            }
            Ok(TurnAccount::Private(lease)) => {
                let mut guard = LaneGuard::private(lease);
                guard.set_session(session.to_string());
                if let Some(shared_home) = self.inner.home.get() {
                    match writer::lock(shared_home, session) {
                        Ok(Some(lock)) => guard.set_session_lock(lock),
                        Ok(None) => {}
                        Err(LockError::Taken) => {
                            return Err(SendError::Account(LaneIssue::OpenElsewhere));
                        }
                        Err(LockError::Io) => {
                            return Err(SendError::Account(LaneIssue::Unavailable));
                        }
                    }
                }
                self.recover_lane_files(lanes.as_ref(), session, &mut guard)?;
                if !guard.shared_sessions() {
                    let shared_home = self
                        .inner
                        .home
                        .get()
                        .ok_or(SendError::Account(LaneIssue::Unavailable))?;
                    let lane_home = guard
                        .home()
                        .ok_or(SendError::Account(LaneIssue::Unavailable))?;
                    if writer::locked(lane_home, session) {
                        return Err(SendError::Account(LaneIssue::OpenElsewhere));
                    }
                    let staged =
                        history::stage_session(shared_home, lane_home, session).map_err(|err| {
                            match err {
                                StageError::Conflict => {
                                    SendError::Account(LaneIssue::HistoryConflict)
                                }
                                _ => SendError::Account(LaneIssue::Unavailable),
                            }
                        })?;
                    guard.set_staged(staged);
                }
                Ok(guard)
            }
            Err(issue) => Err(SendError::Account(issue)),
        }
    }
    pub(super) fn release_draft(&self, draft: Option<&str>) {
        if let Some(draft) = draft {
            self.state().drafts_starting.remove(draft);
        }
    }

    pub(super) fn acquire_for_start(
        &self,
        session: Option<&str>,
        start: Option<&StartAccount>,
    ) -> Result<LaneGuard, SendError> {
        if session.is_some() {
            return self.acquire_lane(session);
        }
        let Some(start) = start else {
            return Ok(LaneGuard::none());
        };
        let lanes = self
            .inner
            .lanes
            .get()
            .ok_or(SendError::Account(LaneIssue::Unavailable))?;
        let guard = match lanes.acquire_start(start) {
            Ok(TurnAccount::Default | TurnAccount::Active) => LaneGuard::none(),
            Ok(TurnAccount::Private(lease)) => LaneGuard::private(lease),
            Err(issue) => return Err(SendError::Account(issue)),
        };
        if let Err(issue) = lanes.begin_pending_start(start, guard.home(), guard.shared_sessions())
        {
            return Err(SendError::Account(issue));
        }
        Ok(guard)
    }

    pub(super) fn clear_pending_start(&self, start: Option<&StartAccount>) {
        if let (Some(start), Some(lanes)) = (start, self.inner.lanes.get()) {
            lanes.clear_pending_start(&start.pending_id);
        }
    }

    pub(super) fn never_followed(
        &self,
        request: &Request,
        session: Option<&str>,
        handed: Handed,
        put_off: &mut SyncBack,
    ) -> SendError {
        let (process, mut lane, unnamed) = handed;
        process.kill();
        *put_off = lane.finish();
        self.clear_pending_start(request.start_account.as_ref());
        drop(unnamed);
        if let Some(session) = session {
            self.state().running.remove(session);
            self.inner.sink.event(TurnEvent::Ended {
                session: Some(session.to_string()),
                failure: Some(GAVE_UP.to_string()),
            });
        }
        SendError::Spawn(GAVE_UP.to_string())
    }

    pub(super) fn note_put_off(&self, sync: SyncBack, session: Option<&str>) {
        let put_off = matches!(sync, SyncBack::Deferred | SyncBack::Io);
        if let (Some(session), Some(lanes)) = (session.filter(|_| put_off), self.inner.lanes.get())
        {
            lanes.history_put_off(session);
        }
    }

    fn reserve_named(&self, thread_id: &str, folder: &str, lane: &mut LaneGuard) {
        let private = lane.home().is_some();
        {
            let mut state = self.state();
            let folder = folder.to_string();
            state.reserved.insert(thread_id.to_string(), folder);
            if private {
                state.reserved_private.insert(thread_id.to_string());
            }
        }
        if let Some(shared_home) = self.inner.home.get().filter(|_| private) {
            if let Ok(Some(lock)) = writer::lock(shared_home, thread_id) {
                lane.set_session_lock(lock);
            }
        }
    }

    pub(super) fn release_named(&self, thread_id: &str) {
        let mut state = self.state();
        state.reserved.remove(thread_id);
        state.reserved_private.remove(thread_id);
    }

    pub(super) fn record_named_start(
        &self,
        process: &Arc<dyn ToolProcess>,
        thread_id: &str,
        start: &StartAccount,
        lane: &mut LaneGuard,
        announce: &mut Option<Announce>,
    ) -> bool {
        let Some(lanes) = self.inner.lanes.get() else {
            process.interrupt();
            process.kill();
            let err = SendError::Account(LaneIssue::RecordFailed);
            let msg = self.send_error_text(&err);
            if let Some(tx) = announce.take() {
                let _ = tx.send(Err(err));
            }
            self.inner.sink.event(TurnEvent::Ended {
                session: None,
                failure: Some(msg),
            });
            return false;
        };
        self.reserve_named(thread_id, &start.folder, lane);
        if let Err(issue) = lanes.record_start(thread_id, start) {
            lanes.mark_pending_failed(start, Some(thread_id));
            process.interrupt();
            process.kill();
            let err = SendError::Account(issue);
            let msg = self.send_error_text(&err);
            if let Some(tx) = announce.take() {
                let _ = tx.send(Err(err));
            }
            self.inner.sink.event(TurnEvent::Ended {
                session: None,
                failure: Some(msg),
            });
            return false;
        }
        lane.set_session(thread_id.to_string());
        if let Some(shared_home) = self.inner.home.get() {
            if lane.home().is_some() && !lane.shared_sessions() {
                lane.set_shared_home(shared_home.clone());
                lane.writes(thread_id);
            }
        }
        lanes.notify_started();
        true
    }
}
