use super::*;
use notchling_engine::removed_sessions::{Removals, Removed};

impl AgyOps {
    pub fn keeping_removals_in(self, data_dir: PathBuf) -> AgyOps {
        let _ = self.removals.set(Arc::new(Removals::new(data_dir)));
        self
    }

    pub fn removals(&self) -> Option<Arc<Removals>> {
        self.removals.get().cloned()
    }

    pub(crate) fn removed(&self) -> Arc<Removed> {
        self.removals
            .get()
            .map(|removals| removals.current())
            .unwrap_or_default()
    }

    pub fn runs(&self, row: &str) -> bool {
        row.strip_prefix("agy:").is_some_and(|session| {
            self.busy_turn(row)
                || (self.app.is_app(session) && self.app.read(session, CONVERSATION_BYTES).working)
        })
    }

    fn last_used(&self, session: &str) -> Option<f64> {
        self.rows()
            .into_iter()
            .chain(self.app.rows())
            .find(|row| row.id == session)
            .map(|row| row.modified)
            .or_else(|| lock(&self.shared.started).get(session).map(|s| s.at))
    }

    pub(crate) fn remove_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        let row = row_id(&session);
        let used = self
            .last_used(&session)
            .filter(|used| !self.removed().hides(&row, used * 1000.0))
            .ok_or_else(|| bad("No such session.").with_reason("no_session"))?;
        if self.runs(&row) {
            return Err(bad(notchling_locale::chat::session_remove_running()).with_reason("usage"));
        }
        let removals = self
            .removals
            .get()
            .ok_or_else(|| failed(notchling_locale::chat::session_remove_failed()))?;
        self.shared.told(&session, Turn::Ended);
        self.runner.close(&session);
        removals
            .remember(&row, now_secs().max(used) * 1000.0)
            .map_err(failed)?;
        if let Some(outbox) = self.outbox.get() {
            outbox.remove_session(&row);
        }
        lock(&self.shared.started).remove(&session);
        self.shared.room.publish(
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &json!({"id": row, "session": session, "row": Value::Null, "deleted": true}),
        );
        Ok(json!({"removed": true}))
    }
}

#[cfg(test)]
#[path = "removal_tests.rs"]
mod tests;
