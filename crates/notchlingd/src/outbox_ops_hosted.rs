use super::*;

const NOT_YOURS: &str = "That isn't your message.";
const UNSAY_USAGE: &str = "session.unsay takes {\"id\": text, \"outbox\": text}";

impl OutboxOps {
    pub(super) fn take_back_hosted(&self, row: &Row) -> Result<Value, ApiError> {
        let host = self
            .notchling
            .get()
            .ok_or_else(|| failed("Notchling Agent can't run here."))?;
        let id = row
            .session
            .strip_prefix("notchling:")
            .unwrap_or(&row.session);
        if !host.take_back(id, &row.id)? {
            return Err(failed(DELIVERED));
        }
        if let Ok(true) = self.store.delete(&row.id) {
            self.publish_removed(&row.id, &row.session, "removed");
            self.emit_then(row, OutboxThen::Removed);
        }
        self.wake_session(&row.session);
        Ok(json!({"removed": true}))
    }

    pub(super) fn unsay(&self, args: &Value) -> Result<Value, ApiError> {
        let (Ok(id), Ok(outbox)) = (text_arg(args, "id"), text_arg(args, "outbox")) else {
            return Err(bad(UNSAY_USAGE));
        };
        let me = bound_identity()
            .filter(|who| who.verified)
            .and_then(|who| who.session)
            .ok_or_else(|| bad("Only a session can take back its own message."))?;
        let row = self
            .store
            .get(outbox)
            .map_err(|_| save_failed())?
            .filter(|row| row.session == self.key_of(id))
            .ok_or_else(|| bad(NO_MESSAGE))?;
        let own = row
            .options
            .as_ref()
            .and_then(|o| o.get("by"))
            .and_then(Value::as_str);
        if own != Some(me.as_str()) {
            return Err(forbidden(NOT_YOURS));
        }
        self.remove(&json!({"id": row.id}))?;
        Ok(json!({"unsaid": true}))
    }
}
