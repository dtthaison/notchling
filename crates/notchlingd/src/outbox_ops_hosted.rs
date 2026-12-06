use super::*;
use std::time::{Duration, Instant};

const WATCH_WAIT: Duration = Duration::from_millis(500);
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
    fn hold_row(&self, id: &str, watching: bool) -> Option<HostedHold<'_>> {
        let mut held = lock(&self.hosting);
        if held.contains_key(id) {
            return None;
        }
        held.insert(id.to_string(), watching);
        Some(HostedHold {
            ops: self,
            id: id.to_string(),
        })
    }

    pub(crate) fn hold_watch(&self, id: &str) -> Option<HostedHold<'_>> {
        self.hold_row(id, true)
    }

    fn hold_to_take_back(&self, id: &str) -> Option<HostedHold<'_>> {
        let deadline = Instant::now() + WATCH_WAIT;
        loop {
            if let Some(hold) = self.hold_row(id, false) {
                return Some(hold);
            }
            let watching = lock(&self.hosting).get(id).copied().unwrap_or(false);
            if !watching || Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn take_back_hosted(&self, row: &Row) -> Result<Value, ApiError> {
        let host = self
            .notchling
            .get()
            .ok_or_else(|| failed("Notchling Agent can't run here."))?;
        let Some(_hold) = self.hold_to_take_back(&row.id) else {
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
        let deleted = self.store.delete(&row.id);
        if let Ok(true) = deleted {
            self.publish_removed(&row.id, &row.session, "removed");
            self.emit_then(row, OutboxThen::Removed);
        }
        self.wake_session(&row.session);
        deleted.map_err(|_| save_failed())?;
        Ok(json!({"removed": true}))
    }

    pub(crate) fn take_back_latest(&self, id: &str) -> Result<Value, ApiError> {
        let key = self.key_of(id);
        let latest = self
            .store
            .list(Some(&key))
            .map_err(|_| save_failed())?
            .into_iter()
            .rev()
            .find(|row| {
                row.tool == Tool::Notchling
                    && matches!(row.state, State::Queued | State::Waiting | State::InQueue)
            })
            .ok_or_else(|| bad("nothing is queued"))?;
        self.remove_row(&latest, Some(latest.state), false)?;
        Ok(json!({"taken": true}))
    }

    pub(super) fn remove_row(
        &self,
        row: &Row,
        only: Option<State>,
        marked: bool,
    ) -> Result<Value, ApiError> {
        if row.tool == Tool::Notchling && row.state == State::InQueue {
            return self.take_back_hosted(row);
        }
        match self
            .store
            .remove_when(&row.id, only)
            .map_err(|_| save_failed())?
        {
            (Change::Done, _) => {}
            (Change::Busy, _) => return Err(self.busy_refusal(&row.id)),
            (Change::Missing, _) => return Err(bad(NO_MESSAGE)),
            (Change::Stale, _) => return Err(failed(CHANGED)),
        }
        if marked {
            self.publish_removed(&row.id, &row.session, "sent");
            self.emit_then(row, OutboxThen::MarkedSent);
        } else {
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
            .filter(|row| row.session == self.key_of(id) && row.tool == Tool::Notchling)
            .ok_or_else(|| bad(NO_MESSAGE))?;
        let own = row
            .options
            .as_ref()
            .and_then(|o| o.get("by"))
            .and_then(Value::as_str);
        if own != Some(me.as_str()) {
            return Err(forbidden(NOT_YOURS));
        }
        self.unsay_row(&row)
    }

    pub(crate) fn unsay_row(&self, row: &Row) -> Result<Value, ApiError> {
        if row.state == State::Unsure {
            return Err(failed(MAY_BE_IN));
        }
        self.remove_row(row, Some(row.state), false)?;
        Ok(json!({"unsaid": true}))
    }
}
