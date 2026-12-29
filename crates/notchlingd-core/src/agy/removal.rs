use super::*;
use crate::agy_programs::{without_ended, Programs};
use notchling_engine::removed_sessions::{Removals, Removed};
use notchling_engine::tools::agy::app_store;

fn now_ms() -> i64 {
    (now_secs() * 1000.0) as i64
}

pub(super) fn copied_since() -> i64 {
    now_ms() - COPY_REUSE.as_millis() as i64
}

impl AgyOps {
    pub fn keeping_removals_in(self, data_dir: PathBuf) -> AgyOps {
        let _ = self.removals.set(Arc::new(Removals::new(data_dir)));
        self
    }

    pub(crate) fn set_programs(&self, programs: Programs) {
        self.app.set_held(programs.app);
        let _ = self.cli_held.set(programs.cli);
    }

    pub fn removals(&self) -> Option<Arc<Removals>> {
        self.removals.get().cloned()
    }

    pub(super) fn removed_after<'a>(
        &self,
        rows: impl IntoIterator<Item = &'a Row>,
        read_ms: i64,
    ) -> Arc<Removed> {
        let counted = rows.into_iter().map(|row| (row.row_id(), row.steps));
        self.removals
            .get()
            .map(|removals| removals.seen(counted, read_ms))
            .unwrap_or_default()
    }

    pub(super) fn sent_to(&self, session: &str, before: Option<crate::control_stops::StopBefore>) {
        let row = row_id(session);
        crate::control_stops::clear_stop_after_in(self.outbox.get().map(Arc::as_ref), &row, before);
        if let Some(removals) = self.removals.get() {
            let _ = removals.forget(&row);
        }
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

    fn stored_rows(&self) -> Vec<Row> {
        let (root, copy_dir) = (&self.setup.root, &self.setup.copy_dir);
        let now = now_secs();
        let mut rows = summaries::rows_cached(root, copy_dir, now, Duration::ZERO);
        rows.extend(app_store::rows_cached(root, copy_dir, now, Duration::ZERO));
        rows
    }

    pub(crate) fn remove_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = self.session_arg(args)?;
        let row = row_id(&session);
        let asked = now_ms();
        let stored = self.stored_rows();
        let removed = self.removed_after(&stored, asked);
        let counted = stored.iter().filter(|found| found.id == session);
        let counts: Vec<_> = counted.filter_map(|found| found.steps).collect();
        let known = stored.iter().any(|found| found.id == session)
            || self.app.rows().iter().any(|found| found.id == session)
            || lock(&self.shared.started).contains_key(&session);
        if !known || removed.hides(&row) {
            return Err(bad("No such session.").with_reason("no_session"));
        }
        if self.runs(&row) {
            return Err(bad(notchling_locale::chat::session_remove_running()).with_reason("usage"));
        }
        let removals = self
            .removals
            .get()
            .ok_or_else(|| failed(notchling_locale::chat::session_remove_failed()))?;
        self.shared.told(&session, Turn::Ended);
        self.runner.close(&session);
        removals.remember(&row, now_ms(), counts).map_err(failed)?;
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
