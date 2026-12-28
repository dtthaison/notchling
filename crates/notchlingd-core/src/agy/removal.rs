use super::*;
use crate::agy_programs::{without_ended, Programs};
use notchling_engine::removed_sessions::{Hidden, Removals};
use notchling_engine::tools::agy::marks;

impl AgyOps {
    pub fn keeping_removals_in(self, data_dir: PathBuf) -> AgyOps {
        let (root, copy_dir) = (self.setup.root.clone(), self.setup.copy_dir.clone());
        let removals =
            Removals::new(data_dir).measured_by(Arc::new(move || marks::lengths(&root, &copy_dir)));
        let _ = self.removals.set(Arc::new(removals));
        self
    }

    pub(crate) fn set_programs(&self, programs: Programs) {
        self.app.set_held(programs.app);
        let _ = self.cli_held.set(programs.cli);
    }

    pub fn removals(&self) -> Option<Arc<Removals>> {
        self.removals.get().cloned()
    }

    pub(crate) fn hidden(&self) -> Hidden {
        self.removals
            .get()
            .map(|removals| removals.hidden())
            .unwrap_or_default()
    }

    pub fn runs(&self, row: &str) -> bool {
        row.strip_prefix("agy:").is_some_and(|session| {
            self.busy_turn(row)
                || if self.app.is_app(session) {
                    self.app.read(session, CONVERSATION_BYTES).working
                } else {
                    self.listed_running(session)
                }
        })
    }

    fn listed_running(&self, session: &str) -> bool {
        let rows = self.rows();
        let rows = match self.cli_held.get() {
            Some(held) => without_ended(rows, held),
            None => rows,
        };
        rows.iter().any(|row| row.id == session && row.running)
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
            .filter(|used| !self.hidden().hides(&row, used * 1000.0))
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
