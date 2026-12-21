use super::store::{BotStore, StoreError};
use rusqlite::params;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSession {
    pub run: String,
    pub session: String,
    pub tool: String,
    pub pid: Option<u32>,
    pub bound: i64,
}

impl BotStore {
    pub fn record_run_session(&self, row: &RunSession) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO bot_run_sessions (run, session, tool, pid, bound_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(run, session) DO UPDATE SET tool = ?3, pid = ?4, bound_ms = ?5",
            params![row.run, row.session, row.tool, row.pid, row.bound],
        )?;
        Ok(())
    }

    pub fn run_sessions(&self, run: &str) -> Result<Vec<RunSession>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT run, session, tool, pid, bound_ms FROM bot_run_sessions
             WHERE run = ?1 ORDER BY bound_ms, session",
        )?;
        let rows = query.query_map(params![run], |r| {
            Ok(RunSession {
                run: r.get(0)?,
                session: r.get(1)?,
                tool: r.get(2)?,
                pid: r.get(3)?,
                bound: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn runs_of_session(&self, session: &str) -> Result<Vec<String>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT run FROM bot_run_sessions WHERE session = ?1 ORDER BY bound_ms, run",
        )?;
        let rows = query.query_map(params![session], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

#[cfg(test)]
#[path = "run_sessions_tests.rs"]
mod tests;
