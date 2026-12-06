use super::{Owed, Postman, LAND_BACKOFF_MS, LAND_TRIES};
use notchling_engine::outbox::Row;
use notchling_events::kinds::agents::OutboxThen;
use std::time::Duration;

impl Postman {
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
            Owed::Found(row) => {
                match self
                    .inner
                    .ops
                    .store()
                    .delete_unsure(&row.id, row.updated_ms)
                {
                    Ok(true) => self.announce_sent(row),
                    Ok(false) => true,
                    Err(_) => false,
                }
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
