use notchling_engine::control::ControlError;
use notchling_engine::inbox::clean_reason;
use notchling_engine::reply::exec::Failure;
use notchling_events::kinds::agents::RespawnEnd;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::typing_locks::TypingLocks;

pub(crate) const STARTING_MS: i64 = 60_000;

type Slow = HashMap<String, (i64, String)>;

#[derive(Default)]
pub(crate) struct Respawns {
    locks: TypingLocks,
    slow: Mutex<Slow>,
}

impl Respawns {
    pub(crate) fn for_job(&self, job: &str) -> Arc<Mutex<()>> {
        self.locks.for_job(job)
    }

    fn slow(&self) -> MutexGuard<'_, Slow> {
        self.slow.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn out_of_time(&self, job: &str, now_ms: i64, why: &str) {
        self.slow().insert(job.into(), (now_ms, why.into()));
    }

    pub(crate) fn still_starting(&self, job: &str, now_ms: i64) -> Option<String> {
        let mut slow = self.slow();
        slow.retain(|_, (at, _)| (0..STARTING_MS).contains(&(now_ms - *at)));
        slow.get(job).map(|(_, why)| why.clone())
    }

    pub(crate) fn came_up(&self, job: &str) {
        self.slow().remove(job);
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
