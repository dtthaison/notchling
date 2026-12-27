use super::{lock, ClaudeCourier, Memo};
use crate::outbox_verify::LOOK_GAP_MS;
use notchling_engine::control::run::ControlError;
use notchling_engine::outbox::{Row, WAKE_AFTER_MS};
use notchling_engine::sessions::fresh::{Ended, StopId};

#[derive(Clone, Copy)]
pub(super) struct Vanished {
    since_ms: i64,
    looked_ms: i64,
    tried_ms: Option<i64>,
}

impl Vanished {
    fn first(now_ms: i64) -> Vanished {
        Vanished {
            since_ms: now_ms,
            looked_ms: now_ms,
            tried_ms: None,
        }
    }

    fn again(self, row: &Row, now_ms: i64) -> Vanished {
        let looked = self.tried_ms.unwrap_or(self.looked_ms).max(self.looked_ms);
        let due = row.next_ms.map_or(looked, |next| next.max(looked));
        if !(looked - LOOK_GAP_MS..=due + LOOK_GAP_MS).contains(&now_ms) {
            return Vanished::first(now_ms);
        }
        Vanished {
            since_ms: self.tried_ms.unwrap_or(self.since_ms),
            looked_ms: now_ms,
            tried_ms: None,
        }
    }

    fn for_good(self) -> bool {
        self.looked_ms - self.since_ms >= WAKE_AFTER_MS
    }
}

impl ClaudeCourier {
    pub(super) fn ended(&self, job: &str) -> Ended {
        match self.files.ended(job) {
            Ended::Vanished | Ended::Done if self.acting.stop_noted(job).is_some() => {
                Ended::Stopped
            }
            ended => ended,
        }
    }

    pub(super) fn stop_id(&self, job: &str) -> Option<StopId> {
        let noted = || self.acting.stop_noted(job).map(StopId::At);
        self.files.stop_id(job).or_else(noted)
    }

    pub(super) fn stopped_meanwhile(&self, row: &Row, before: Option<i64>) -> bool {
        let stop = self.acting.saved_stop(&row.session);
        let new = stop.is_some() && stop != before;
        new || (self.ended(&row.session) == Ended::Stopped && !self.resumed(row))
    }

    pub(super) fn stays_down(&self, row: &Row, ended: Ended) -> bool {
        match ended {
            Ended::Vanished => true,
            Ended::Stopped => !self.resumed(row),
            Ended::No | Ended::Done | Ended::Unknown => false,
        }
    }

    pub(super) fn wakes(&self, row: &Row, ended: Ended) -> bool {
        match ended {
            Ended::Done => true,
            Ended::Stopped => self.resumed(row),
            Ended::Vanished => self.vanished_for_good(row),
            Ended::No | Ended::Unknown => false,
        }
    }

    pub(super) fn asleep(&self, row: &Row) -> bool {
        self.wakes(row, self.ended(&row.session))
    }

    pub(super) fn respawn(&self, row: &Row) -> Result<(), ControlError> {
        self.acting
            .respawn_if(&row.session, &*self.clock, || {
                !self.taken_back(row) && self.asleep(row)
            })
            .map(|_| ())
    }

    fn memo<R>(&self, row: &Row, then: impl FnOnce(&mut Memo) -> R) -> R {
        then(lock(&self.memos).entry(row.session.clone()).or_default())
    }

    pub(super) fn note_vanished(&self, row: &Row, ended: Ended, now_ms: i64) {
        self.memo(row, |memo| {
            memo.vanished = match (ended, memo.vanished) {
                (Ended::Vanished, Some(seen)) => Some(seen.again(row, now_ms)),
                (Ended::Vanished, None) => Some(Vanished::first(now_ms)),
                (Ended::Unknown, seen) => seen,
                (Ended::No | Ended::Stopped | Ended::Done, _) => None,
            }
        });
    }

    fn vanished_for_good(&self, row: &Row) -> bool {
        self.memo(row, |memo| memo.vanished.is_some_and(Vanished::for_good))
    }

    pub(super) fn tried_to_wake(&self, row: &Row) {
        let now_ms = (self.clock)();
        self.memo(row, |memo| {
            if let Some(seen) = &mut memo.vanished {
                seen.tried_ms = Some(now_ms);
            }
        });
    }

    pub(super) fn still_vanished(&self, row: &Row) {
        let now_ms = (self.clock)();
        self.memo(row, |memo| {
            if let Some(seen) = &mut memo.vanished {
                seen.looked_ms = seen.looked_ms.max(now_ms);
            }
        });
    }
}
