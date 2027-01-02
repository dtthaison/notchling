use super::{lock, ClaudeCourier};
use crate::outbox_ops::{OutboxOps, Press};
use crate::outbox_respawn::{shown, Refusal};
use notchling_engine::control::run::{is_untrusted, ControlError};
use notchling_engine::outbox::{Row, Tried};
use notchling_engine::reply::exec::Failure;
use notchling_engine::sessions::fresh::{Ended, StopId};
use notchling_engine::sessions::Agent;
use notchling_events::kinds::agents::RespawnEnd;
use notchling_events::kinds::choices::FailWhy;
use notchling_local_api::{ApiError, ErrorCode};
use std::sync::atomic::Ordering;
use std::sync::Arc;

impl ClaudeCourier {
    pub(super) fn refused(&self, row: &Row, agent: &Agent, why: String) -> Failure {
        let login = agent.config_dir.as_deref();
        let folder = (!self.unprompted(row))
            .then(|| self.acting.claude_refused(&why, agent, login))
            .flatten();
        let trustable = folder.is_some();
        lock(&self.memos)
            .entry(row.session.clone())
            .or_default()
            .untrusted = folder;
        if !trustable {
            return Failure::Wake(shown(&why, None));
        }
        Failure::Untrusted(why)
    }

    pub(super) fn unprompted(&self, row: &Row) -> bool {
        self.acting.outbox().is_some_and(|o| o.unprompted(&row.id))
    }

    pub(super) fn taken_back(&self, row: &Row) -> bool {
        self.acting.outbox().is_some_and(|o| o.taken_back(row))
    }

    pub(super) fn begins_typing(&self, row: &Row) -> bool {
        self.acting.outbox().is_none_or(|o| o.begin_typing(row))
    }

    pub(super) fn forget_refusal(&self, row: &Row) {
        if let Some(memo) = lock(&self.memos).get_mut(&row.session) {
            memo.untrusted = None;
        }
    }

    pub(super) fn resumed(&self, row: &Row) -> bool {
        let answered = lock(&self.memos)
            .get(&row.session)
            .and_then(|memo| memo.resumed.get(&row.id).cloned());
        answered.is_some() && answered == self.stop_id(&row.session)
    }

    pub(super) fn forget_resume(&self, row: &Row) {
        if let Some(memo) = lock(&self.memos).get_mut(&row.session) {
            memo.resumed.remove(&row.id);
        }
    }

    pub fn wakes_for(self: &Arc<Self>, outbox: &OutboxOps) {
        let courier = self.clone();
        outbox.set_resume(Arc::new(move |row, press| courier.resume(row, press)));
        let courier = self.clone();
        outbox.set_stopped_at(Arc::new(move |session| courier.stopped_at(session)));
    }

    fn stopped_at(&self, session: &str) -> Option<StopId> {
        (self.ended(session) == Ended::Stopped)
            .then(|| self.stop_id(session))
            .flatten()
    }

    pub fn resume(&self, row: &Row, press: Press) -> Result<(), ApiError> {
        let woken = matches!(press, Press::Woken(_));
        let stop = match press {
            Press::Button => self.stop_id(&row.session),
            Press::Card(shown) | Press::Woken(shown)
                if self.ended(&row.session) == Ended::Stopped =>
            {
                let now = self.stop_id(&row.session);
                if now.is_none() || now != shown {
                    let stopped = notchling_locale::chat::outbox_stopped();
                    return Err(ApiError::new(ErrorCode::Failed, stopped));
                }
                now
            }
            Press::Card(_) | Press::Woken(_) => None,
        };
        {
            let mut memos = lock(&self.memos);
            let memo = memos.entry(row.session.clone()).or_default();
            if !woken {
                memo.respawn = None;
            }
            memo.resumed.remove(&row.id);
            memo.resumed.extend(stop.map(|stop| (row.id.clone(), stop)));
        }
        if woken {
            return Ok(());
        }
        self.start_for(row).inspect_err(|_| self.forget_resume(row))
    }

    fn start_for(&self, row: &Row) -> Result<(), ApiError> {
        let Err(e) = self.respawn(row) else {
            self.tried_to_wake(row);
            return Ok(());
        };
        self.still_vanished(row);
        let why = e.to_string();
        let Some(agent) = self.files.row(&row.session).filter(Agent::can_reply) else {
            return Err(ApiError::new(ErrorCode::Failed, shown(&why, None)));
        };
        if is_untrusted(&why) && matches!(self.refused(row, &agent, why), Failure::Untrusted(_)) {
            return Ok(());
        }
        let refusal = self.keep_refusal(row, &e);
        self.attach_next(row, refusal);
        Ok(())
    }

    fn keep_refusal(&self, row: &Row, error: &ControlError) -> Refusal {
        let refusal = Refusal::of(error);
        if let Some(file) = &self.acting.reply_screen_file {
            crate::reply_screen::keep_respawn(file, &row.session, &refusal.why, (self.clock)());
        }
        refusal
    }

    fn attach_next(&self, row: &Row, refusal: Refusal) {
        lock(&self.memos)
            .entry(row.session.clone())
            .or_default()
            .respawn = Some((row.id.clone(), refusal));
    }

    pub(super) fn earlier_refusal(&self, row: &Row) -> Option<Refusal> {
        let kept = lock(&self.memos).get_mut(&row.session)?.respawn.take();
        kept.filter(|(id, _)| *id == row.id)
            .map(|(_, refusal)| refusal)
    }

    pub(super) fn start_again(&self, row: &Row, agent: &Agent) -> Result<Option<Refusal>, Failure> {
        if let Some(earlier) = self.earlier_refusal(row) {
            return Ok(Some(earlier));
        }
        let Err(e) = self.respawn(row) else {
            return Ok(None);
        };
        let why = e.to_string();
        if is_untrusted(&why) {
            let failure = self.refused(row, agent, why);
            if matches!(failure, Failure::Untrusted(_)) {
                self.note(
                    row,
                    agent,
                    Some(FailWhy::Untrusted),
                    Some(RespawnEnd::Refused),
                );
                return Err(failure);
            }
        }
        self.forget_refusal(row);
        let refusal = self.keep_refusal(row, &e);
        let up = || self.ended(&row.session) == Ended::No && self.files.runs(&row.session);
        if refusal.end == RespawnEnd::TimedOut {
            if !up() {
                self.note(row, agent, Some(FailWhy::Timeout), Some(refusal.end));
                self.attach_next(row, refusal);
                return Err(Failure::Timeout);
            }
            self.acting.respawns.came_up(&row.session);
        }
        Ok(Some(refusal))
    }

    pub(super) fn never_woke(&self, row: &Row, refusal: Option<&Refusal>) -> Option<Failure> {
        let refusal = refusal?;
        let asleep = !self.stopped.load(Ordering::SeqCst) && self.asleep(row);
        asleep.then(|| Failure::Wake(refusal.why.clone()))
    }

    pub(super) fn why_asleep(
        &self,
        row: &Row,
        agent: &Agent,
        failure: Failure,
        tried: Tried,
        refusal: Option<&Refusal>,
    ) -> Failure {
        let failure = match failure {
            Failure::Timeout | Failure::NoInput | Failure::Pty(_) if !tried.pasted => {
                self.never_woke(row, refusal).unwrap_or(failure)
            }
            other => other,
        };
        match failure {
            Failure::Wake(why) if is_untrusted(&why) => self.refused(row, agent, why),
            Failure::Wake(why) => Failure::Wake(shown(&why, refusal)),
            other => other,
        }
    }
}
