use rusqlite::{params, OptionalExtension};

use super::store::{BotStore, StoreError};
use super::verify_post::Posting;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerdictRow {
    pub project: String,
    pub repo: String,
    pub number: u64,
    pub class: String,
    pub outcome: String,
    pub detail: String,
    pub duplicate_of: Option<u64>,
    pub missing: Vec<String>,
    pub test: Option<String>,
    pub issue_hash: String,
    pub trust: Option<String>,
    pub confidence: Option<String>,
    pub posting: Posting,
    pub ran_on: Option<String>,
    pub created_ms: i64,
}

const FIELDS: &str = "project, repo, number, class, outcome, detail, duplicate_of, missing, test,
                      issue_hash, created_ms, trust, confidence, ran_on, posting";

fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<VerdictRow> {
    let missing: String = r.get(7)?;
    Ok(VerdictRow {
        project: r.get(0)?,
        repo: r.get(1)?,
        number: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
        class: r.get(3)?,
        outcome: r.get(4)?,
        detail: r.get(5)?,
        duplicate_of: r
            .get::<_, Option<i64>>(6)?
            .and_then(|n| u64::try_from(n).ok()),
        missing: serde_json::from_str(&missing).unwrap_or_default(),
        test: r.get(8)?,
        issue_hash: r.get(9)?,
        created_ms: r.get(10)?,
        trust: r.get(11)?,
        confidence: r.get(12)?,
        ran_on: r.get(13)?,
        posting: r
            .get::<_, Option<String>>(14)?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
    })
}

fn encode(post: &Posting) -> Result<String, StoreError> {
    serde_json::to_string(post).map_err(|e| StoreError::Db(e.to_string()))
}

impl BotStore {
    pub fn change_post(&self, row: &VerdictRow, after: &Posting) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_verdicts SET posting=?1 WHERE project=?2 AND repo=?3 AND number=?4
             AND issue_hash=?5 AND created_ms=?6 AND outcome=?7 AND (posting IS NULL OR posting=?8)",
            params![encode(after)?,row.project,row.repo.to_ascii_lowercase(),row.number as i64,
                    row.issue_hash,row.created_ms,row.outcome,encode(&row.posting)?],
        )? == 1)
    }

    pub fn verdict_cards(&self) -> Result<Vec<VerdictRow>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT {FIELDS} FROM bot_verdicts WHERE json_extract(posting, '$.card') IS NOT NULL"
        ))?;
        let rows = stmt.query_map([], read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn put_verdict(&self, row: &VerdictRow) -> Result<(), StoreError> {
        let missing = serde_json::to_string(&row.missing).unwrap_or_else(|_| "[]".into());
        self.lock().execute(
            "INSERT INTO bot_verdicts (repo, number, project, class, outcome, detail,
                                       duplicate_of, missing, test, issue_hash, created_ms,
                                       trust, confidence, ran_on, posting)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(repo, number) DO UPDATE SET
                 project = ?3, class = ?4, outcome = ?5, detail = ?6, duplicate_of = ?7,
                 missing = ?8, test = ?9, issue_hash = ?10, created_ms = ?11,
                 trust = ?12, confidence = ?13, ran_on = ?14, posting = ?15",
            params![
                row.repo.to_ascii_lowercase(),
                row.number as i64,
                row.project,
                row.class,
                row.outcome,
                row.detail,
                row.duplicate_of.map(|n| n as i64),
                missing,
                row.test,
                row.issue_hash,
                row.created_ms,
                row.trust,
                row.confidence,
                row.ran_on,
                encode(&row.posting)?
            ],
        )?;
        Ok(())
    }

    pub fn verdict(&self, repo: &str, number: u64) -> Result<Option<VerdictRow>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                &format!("SELECT {FIELDS} FROM bot_verdicts WHERE repo = ?1 AND number = ?2"),
                params![repo.to_ascii_lowercase(), number as i64],
                read,
            )
            .optional()?)
    }

    pub fn latest_verdicts(
        &self,
        project: &str,
        limit: u32,
    ) -> Result<Vec<VerdictRow>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT {FIELDS} FROM bot_verdicts WHERE project = ?1
             ORDER BY created_ms DESC, number DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![project, limit], read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn verdict_states(&self, repo: &str) -> Result<Vec<(u64, String, i64)>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(
            "SELECT number, outcome, created_ms FROM bot_verdicts WHERE repo = ?1 ORDER BY number",
        )?;
        let rows = stmt.query_map(params![repo.to_ascii_lowercase()], |r| {
            Ok((
                u64::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
#[path = "verdict_state_tests.rs"]
mod tests;
