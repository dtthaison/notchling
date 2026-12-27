use super::{earliest, Owed, Postman, LAND_BACKOFF_MS, LAND_TRIES, TICK_MS};
use notchling_engine::outbox::{Job, Row, State, Tool, GONE_RECHECK_MS};
use notchling_events::kinds::agents::OutboxThen;
use std::time::Duration;

pub(super) enum Behind {
    Clear,
    Moved,
    Wait(i64),
}

enum Steered {
    None,
    Moved,
    Wait(i64),
}

fn steers(row: &Row, now: i64) -> bool {
    let options = row.options.as_ref();
    let delivery = options.and_then(|options| options.get("delivery"));
    row.tool == Tool::Notchling
        && matches!(row.state, State::Queued | State::Waiting)
        && row.hold_ms.is_none_or(|until| until <= now)
        && delivery.and_then(|delivery| delivery.as_str()) == Some("steer")
}

impl Postman {
    pub(super) fn keep_holder(&self, taken: &Row) {
        if let Some(process) = self.inner.verifier.held_by(taken) {
            let _ = self.inner.ops.store().set_held_by(taken, process);
        }
    }

    pub(super) fn hosted_queue(&mut self, now: i64) -> Option<i64> {
        let listed = self.inner.ops.store().list(Some(&self.session));
        let rows = listed.unwrap_or_default();
        let (timer, moved) = self.watch_hosted(&rows, now);
        if moved {
            return None;
        }
        match self.steer_past(&rows, now) {
            Steered::Moved => None,
            Steered::Wait(at) => earliest(timer, Some(at)),
            Steered::None => timer.or(Some(now + TICK_MS)),
        }
    }

    pub(super) fn recheck_gone(&mut self, row: &Row, now: i64) -> Option<i64> {
        if let Some(at) = self.gone_checked.filter(|at| now - at < GONE_RECHECK_MS) {
            return Some(at + GONE_RECHECK_MS);
        }
        self.gone_checked = Some(now);
        let facts = self.courier().facts(row, now);
        if matches!(facts.job, Job::Missing { .. }) {
            return Some(now + GONE_RECHECK_MS);
        }
        let store = self.inner.ops.store();
        if store
            .requeue(&row.id, &[State::Gone], row.clear_box, now)
            .is_err()
        {
            return Some(now + TICK_MS);
        }
        self.gone_checked = None;
        self.publish(&row.id);
        None
    }

    fn watch_hosted(&mut self, rows: &[Row], now: i64) -> (Option<i64>, bool) {
        let mut timer = None;
        let mut moved = false;
        for row in rows {
            if row.tool != Tool::Notchling || row.state != State::InQueue {
                continue;
            }
            match self.watch(row, now) {
                Some(at) => timer = earliest(timer, Some(at)),
                None => moved = true,
            }
        }
        (timer, moved)
    }

    pub(super) fn hosted_behind(&mut self, head: &Row, now: i64) -> Behind {
        if head.tool != Tool::Notchling || head.state == State::InQueue {
            return Behind::Clear;
        }
        let listed = self.inner.ops.store().list(Some(&self.session));
        match self.watch_hosted(&listed.unwrap_or_default(), now) {
            (_, true) => Behind::Moved,
            (Some(at), false) => Behind::Wait(at),
            (None, false) => Behind::Clear,
        }
    }

    fn steer_past(&mut self, rows: &[Row], now: i64) -> Steered {
        let Some(steer) = rows.iter().find(|row| steers(row, now)) else {
            return Steered::None;
        };
        let timer = self.gate(steer, now);
        match self.inner.ops.store().get(&steer.id) {
            Ok(Some(after)) if matches!(after.state, State::Queued | State::Waiting) => {
                Steered::Wait(timer.unwrap_or(now + TICK_MS))
            }
            Ok(_) => Steered::Moved,
            Err(_) => Steered::Wait(now + TICK_MS),
        }
    }

    pub(super) fn settle(&mut self, owed: Owed) -> bool {
        for attempt in 0..LAND_TRIES {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(LAND_BACKOFF_MS * u64::from(attempt)));
            }
            if self.try_land(&owed) {
                return true;
            }
        }
        self.owed = Some(owed);
        false
    }

    pub(super) fn land(&mut self, owed: Owed) -> bool {
        if self.try_land(&owed) {
            return true;
        }
        self.owed = Some(owed);
        false
    }

    pub(super) fn try_land(&self, owed: &Owed) -> bool {
        match owed {
            Owed::Sent(row) => match self.inner.ops.store().sent(&row.id) {
                Ok(_) => self.announce_sent(row),
                Err(_) => false,
            },
            Owed::Found(row) => match self.inner.ops.store().delete_unmoved(row) {
                Ok(true) => self.announce_sent(row),
                Ok(false) => true,
                Err(_) => false,
            },
            Owed::Back(row) => {
                let now = (self.inner.clock)();
                let Ok(changed) = self.inner.ops.store().take_back(&row.id, now) else {
                    return false;
                };
                if changed {
                    self.publish(&row.id);
                    self.inner.ops.emit_then(row, OutboxThen::Stopped);
                }
                true
            }
            Owed::Moved(step) => {
                let now = (self.inner.clock)();
                let store = self.inner.ops.store();
                let landed = store.set_state(
                    &step.row.id,
                    &[step.from],
                    step.to,
                    step.why,
                    step.next_ms,
                    now,
                );
                let Ok(changed) = landed else {
                    return false;
                };
                if changed {
                    self.publish(&step.row.id);
                    if let Some(then) = step.then {
                        self.inner.ops.emit_then(&step.row, then);
                    }
                }
                true
            }
        }
    }

    pub(super) fn announce_sent(&self, row: &Row) -> bool {
        self.inner
            .ops
            .publish_removed(&row.id, &row.session, "sent");
        self.inner.ops.emit_then(row, OutboxThen::Sent);
        true
    }
}
