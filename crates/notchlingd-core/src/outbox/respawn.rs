use notchling_engine::control::ControlError;
use notchling_engine::inbox::clean_reason;
use notchling_engine::reply::exec::Failure;
use notchling_engine::sessions::fresh::StopId;
use notchling_events::kinds::agents::RespawnEnd;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use crate::typing_locks::TypingLocks;

pub(crate) const STARTING_MS: i64 = 60_000;
pub(crate) const SETTLING_MS: i64 = 15_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    Slow(String),
    Ran {
        from: Option<StopId>,
    },
    Moved {
        from: Option<StopId>,
        lane: Option<String>,
    },
}

fn recent(at: i64, now_ms: i64, lasts_ms: i64) -> bool {
    (-STARTING_MS..lasts_ms).contains(&(now_ms - at))
}

impl Start {
    fn lasts_ms(&self) -> i64 {
        match self {
            Start::Slow(_) => STARTING_MS,
            Start::Ran { .. } | Start::Moved { .. } => SETTLING_MS,
        }
    }

    fn lasts(&self, at: i64, now_ms: i64) -> bool {
        recent(at, now_ms, self.lasts_ms())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Respawned {
    Now,
    JustBefore,
    NotEnded,
}

type Starts = HashMap<String, (i64, Start)>;

#[derive(Default)]
pub(crate) struct Respawns {
    locks: TypingLocks,
    starts: Mutex<Starts>,
    renamed: Mutex<HashMap<String, (i64, String)>>,
    stops: Mutex<Vec<String>>,
}

pub(crate) struct StopRuns<'a> {
    stops: &'a Mutex<Vec<String>>,
    job: String,
}

impl Drop for StopRuns<'_> {
    fn drop(&mut self) {
        let mut stops = stops_in(self.stops);
        if let Some(at) = stops.iter().position(|job| *job == self.job) {
            stops.swap_remove(at);
        }
    }
}

fn stops_in(stops: &Mutex<Vec<String>>) -> MutexGuard<'_, Vec<String>> {
    stops.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Respawns {
    pub(crate) fn for_job(&self, job: &str) -> Arc<Mutex<()>> {
        self.locks.for_job(job)
    }

    pub(crate) fn in_flight(&self, job: &str) -> bool {
        let lock = self.for_job(job);
        let tried = lock.try_lock();
        matches!(tried, Err(TryLockError::WouldBlock))
    }

    pub(crate) fn alone<R>(&self, job: &str, then: impl FnOnce() -> R) -> Option<R> {
        let lock = self.for_job(job);
        let _one = match lock.try_lock() {
            Ok(one) => one,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(then())
    }

    pub(crate) fn stop_runs(&self, job: &str) -> StopRuns<'_> {
        stops_in(&self.stops).push(job.to_string());
        StopRuns {
            stops: &self.stops,
            job: job.to_string(),
        }
    }

    #[cfg(test)]
    pub(crate) fn stop_ran(&self, job: &str) {
        drop(StopRuns {
            stops: &self.stops,
            job: job.to_string(),
        });
    }

    pub(crate) fn stopping(&self, job: &str) -> bool {
        stops_in(&self.stops).iter().any(|stops| stops == job)
    }

    fn starts(&self) -> MutexGuard<'_, Starts> {
        self.starts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mark(&self, job: &str, now_ms: i64, start: Start) {
        self.renames().remove(job);
        self.starts().insert(job.into(), (now_ms, start));
    }

    pub(crate) fn out_of_time(&self, job: &str, now_ms: i64, why: &str) {
        self.mark(job, now_ms, Start::Slow(why.into()));
    }

    pub(crate) fn ran(&self, job: &str, now_ms: i64, from: Option<StopId>) {
        self.mark(job, now_ms, Start::Ran { from });
    }

    pub(crate) fn moved(&self, job: &str, now_ms: i64, from: Option<StopId>, lane: Option<String>) {
        self.mark(job, now_ms, Start::Moved { from, lane });
    }

    fn renames(&self) -> MutexGuard<'_, HashMap<String, (i64, String)>> {
        self.renamed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn renamed(&self, job: &str, now_ms: i64, new: &str) {
        let mut renames = self.renames();
        renames.retain(|_, (at, _)| recent(*at, now_ms, SETTLING_MS));
        renames.insert(job.into(), (now_ms, new.into()));
    }

    pub(crate) fn goes_by(&self, job: &str, now_ms: i64) -> String {
        match self.renames().get(job) {
            Some((at, new)) if recent(*at, now_ms, SETTLING_MS) => new.clone(),
            _ => job.to_string(),
        }
    }

    pub(crate) fn moved_to(&self, job: &str, now_ms: i64) -> Option<Option<String>> {
        match self.starts().get(job)? {
            (at, start @ Start::Moved { lane, .. }) if start.lasts(*at, now_ms) => {
                Some(lane.clone())
            }
            _ => None,
        }
    }

    pub(crate) fn still_starting(
        &self,
        job: &str,
        now_ms: i64,
        stop: Option<&StopId>,
    ) -> Option<Start> {
        let mut starts = self.starts();
        starts.retain(|_, (at, start)| start.lasts(*at, now_ms));
        let (_, start) = starts.get(job)?;
        match start {
            Start::Ran { from } | Start::Moved { from, .. }
                if stop.is_some() && from.as_ref() != stop =>
            {
                None
            }
            start => Some(start.clone()),
        }
    }

    pub(crate) fn came_up(&self, job: &str) {
        self.starts().remove(job);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) end: RespawnEnd,
    pub(crate) why: String,
}

impl Refusal {
    pub(crate) fn of(error: &ControlError) -> Refusal {
        Refusal {
            end: match error {
                ControlError::TimedOut(_) => RespawnEnd::TimedOut,
                _ => RespawnEnd::Refused,
            },
            why: shown(&error.to_string(), None),
        }
    }
}

pub(crate) fn shown(text: &str, refusal: Option<&Refusal>) -> String {
    clean_reason(&crate::search_redact::mask(text))
        .or_else(|| refusal.map(|refusal| refusal.why.clone()))
        .unwrap_or_else(|| notchling_locale::chat::outbox_ended_unresumable().to_string())
}

pub(crate) fn kept(failure: &Failure) -> Failure {
    match failure {
        Failure::Wake(why) => Failure::Wake(shown(why, None)),
        Failure::Untrusted(why) => Failure::Untrusted(shown(why, None)),
        other => other.clone(),
    }
}
