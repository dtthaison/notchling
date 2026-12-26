use super::{earliest, Owed, Postman, LAND_BACKOFF_MS, LAND_TRIES, TICK_MS};
use notchling_engine::outbox::{Row, State, Tool, Why};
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
                let ops = &self.inner.ops;
                let Ok(gone) = ops.store().delete(&row.id) else {
                    return false;
                };
                if gone {
                    ops.publish_removed(&row.id, &row.session, "taken_back");
                    ops.emit_then(row, OutboxThen::Removed);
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

    pub(super) fn came_back(&mut self, row: &Row) -> bool {
        let ops = self.inner.ops.clone();
        if ops.is_followed() {
            return self.settle(Owed::Back(row.clone()));
        }
        let (then, why) = (Some(OutboxThen::Unsure), Some(Why::Restart));
        let moved = self.moved(row, State::Sending, State::Unsure, why, None, then);
        let now = (self.inner.clock)();
        if let Ok(true) = ops.store().step_aside_now(&row.id, now) {
            self.publish(&row.id);
        }
        moved
    }

    pub(super) fn announce_sent(&self, row: &Row) -> bool {
        self.inner
            .ops
            .publish_removed(&row.id, &row.session, "sent");
        self.inner.ops.emit_then(row, OutboxThen::Sent);
        true
    }
}
