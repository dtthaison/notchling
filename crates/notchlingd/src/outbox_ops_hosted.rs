use super::*;
use std::time::{Duration, Instant};

const AGAIN: usize = 4;
const WATCH_WAIT: Duration = Duration::from_millis(500);
const NOT_YOURS: &str = "That isn't your message.";
const MAY_BE_IN: &str = "That message may already be in the session.";
const UNSAY_USAGE: &str = "session.unsay takes {\"id\": text, \"outbox\": text}";

enum Attempt {
    Taken,
    Skip,
    Again,
}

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
    pub(crate) fn hold_row(&self, id: &str, watching: bool) -> Option<HostedHold<'_>> {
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
            {
                let mut held = lock(&self.hosting);
                match held.get(id).copied() {
                    None => {
                        held.insert(id.to_string(), false);
                        return Some(HostedHold {
                            ops: self,
                            id: id.to_string(),
                        });
                    }
                    Some(false) => return None,
                    Some(true) => {}
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn take_back_hosted(&self, row: &Row) -> Result<Value, ApiError> {
        let Some(_hold) = self.hold_to_take_back(&row.id) else {
            return Err(self.busy_refusal(&row.id));
        };
        let row = match self.store.get(&row.id).map_err(|_| save_failed())? {
            Some(now) if now.state == State::InQueue => now,
            Some(_) => return Err(failed(CHANGED)),
            None => return Err(failed(DELIVERED)),
        };
        self.take_back_from_host(&row)
    }

    fn take_back_from_host(&self, row: &Row) -> Result<Value, ApiError> {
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
        let deleted = self.store.delete(&row.id);
        if let Ok(true) = deleted {
            self.publish_removed(&row.id, &row.session, "removed");
            self.emit_then(row, OutboxThen::Removed);
        }
        self.wake_session(&row.session);
        deleted.map_err(|_| save_failed())?;
        Ok(json!({"removed": true}))
    }

    fn host_may_hold(&self, row: &Row) -> bool {
        let Some(host) = self.notchling.get() else {
            return false;
        };
        let id = row
            .session
            .strip_prefix("notchling:")
            .unwrap_or(&row.session);
        host.landed(id, &row.id) != Landed::No
    }

    fn take_back_one(&self, id: &str) -> Result<Attempt, ApiError> {
        let Some(_hold) = self.hold_to_take_back(id) else {
            return Err(self.busy_refusal(id));
        };
        let Some(row) = self.store.get(id).map_err(|_| save_failed())? else {
            return Ok(Attempt::Skip);
        };
        if !matches!(row.state, State::Queued | State::Waiting | State::InQueue) {
            return Ok(Attempt::Skip);
        }
        if row.state == State::InQueue || self.host_may_hold(&row) {
            self.take_back_from_host(&row)?;
            return Ok(Attempt::Taken);
        }
        match self
            .store
            .remove_when(&row.id, Some(row.state))
            .map_err(|_| save_failed())?
        {
            (Change::Done, _) => {}
            (Change::Stale, _) => return Ok(Attempt::Again),
            (Change::Busy, _) => return Err(self.busy_refusal(&row.id)),
            (Change::Missing, _) => return Ok(Attempt::Skip),
        }
        self.publish_removed(&row.id, &row.session, "removed");
        self.emit_then(&row, OutboxThen::Removed);
        self.wake_session(&row.session);
        Ok(Attempt::Taken)
    }

    pub(crate) fn take_back_latest(&self, id: &str) -> Result<Value, ApiError> {
        let key = self.key_of(id);
        let candidates: Vec<String> = self
            .store
            .list(Some(&key))
            .map_err(|_| save_failed())?
            .into_iter()
            .rev()
            .filter(|row| {
                row.tool == Tool::Notchling
                    && matches!(row.state, State::Queued | State::Waiting | State::InQueue)
            })
            .map(|row| row.id)
            .collect();
        for candidate in candidates {
            for _ in 0..AGAIN {
                match self.take_back_one(&candidate)? {
                    Attempt::Taken => return Ok(json!({"taken": true})),
                    Attempt::Skip => break,
                    Attempt::Again => {}
                }
            }
        }
        Err(bad("nothing is queued"))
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
