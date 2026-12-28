use notchling_engine::outbox::Change;
use serde_json::{json, Value};

use super::OutboxOps;

impl OutboxOps {
    pub(super) fn says(&self, id: &str, text: &str) -> bool {
        matches!(self.store.get(id), Ok(Some(row)) if row.text == text)
    }

    pub(super) fn already_edited(&self, id: &str) -> Value {
        if let Ok(Some(row)) = self.store.get(id) {
            let freed = row.hold_ms.is_some()
                && matches!(self.store.hold(id, None, self.now()), Ok(Change::Done));
            if let (true, Ok(Some(free))) = (freed, self.store.get(id)) {
                self.publish_changed(&free);
                self.wake_session(&row.session);
            }
        }
        json!({"edited": true})
    }
}
