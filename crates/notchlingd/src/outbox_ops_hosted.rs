use super::*;

const NOT_YOURS: &str = "That isn't your message.";
const MAY_BE_IN: &str = "That message may already be in the session.";
const UNSAY_USAGE: &str = "session.unsay takes {\"id\": text, \"outbox\": text}";

pub(crate) struct HostedHold<'a> {
    ops: &'a OutboxOps,
    id: String,
}

impl Drop for HostedHold<'_> {
    fn drop(&mut self) {
        lock(&self.ops.hosting).remove(&self.id);
    }
}

impl OutboxOps {
    pub(crate) fn hold_hosted(&self, id: &str) -> Option<HostedHold<'_>> {
        lock(&self.hosting)
            .insert(id.to_string())
            .then(|| HostedHold {
                ops: self,
                id: id.to_string(),
            })
    }

    pub(super) fn take_back_hosted(&self, row: &Row) -> Result<Value, ApiError> {
        let host = self
            .notchling
            .get()
            .ok_or_else(|| failed("Notchling Agent can't run here."))?;
        let Some(_hold) = self.hold_hosted(&row.id) else {
            return Err(self.busy_refusal(&row.id));
        };
        let row = match self.store.get(&row.id).map_err(|_| save_failed())? {
            Some(now) if now.state == State::InQueue => now,
            Some(_) => return Err(failed(CHANGED)),
            None => return Err(failed(DELIVERED)),
        };
        let row = &row;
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
        if row.state == State::Unsure {
            return Err(failed(MAY_BE_IN));
        }
        self.remove(&json!({"id": row.id}))?;
        Ok(json!({"unsaid": true}))
    }
}
