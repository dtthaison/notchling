use rusqlite::{params, OptionalExtension};

use super::store::{BotStore, StoreError};
use crate::delivery::tier::Rules;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadPass {
    pub repo: String,
    pub pull: u64,
    pub head: String,
    pub passed: bool,
    pub reason: String,
    pub links: Vec<u64>,
    pub bugs: Vec<u64>,
    pub body: String,
    pub created_ms: i64,
}

impl HeadPass {
    pub fn covers(&self, links: &[u64], bugs: &[u64]) -> bool {
        self.passed
            && links.iter().all(|n| self.links.contains(n))
            && bugs.iter().all(|n| self.bugs.contains(n))
    }
}

pub fn changes_a_test(diff: &str, rules: &Rules) -> bool {
    let (mut test, mut lines) = (false, false);
    for line in diff.lines() {
        if let Some(names) = line.strip_prefix("diff --git ") {
            let path = names.rsplit_once(" b/").map(|(_, path)| path);
            test = path.is_some_and(|path| rules.is_test(path));
            lines = false;
        } else if line.starts_with("@@ ") {
            lines = true;
        } else if test && lines && line.starts_with('+') {
            return true;
        }
    }
    false
}

fn numbers(column: usize, text: &str) -> rusqlite::Result<Vec<u64>> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn as_text(numbers: &[u64]) -> Result<String, StoreError> {
    serde_json::to_string(numbers).map_err(|e| StoreError::Db(e.to_string()))
}

const HEADS_KEPT: u32 = 5;

impl BotStore {
    pub fn put_head_pass(&self, row: &HeadPass) -> Result<(), StoreError> {
        let repo = row.repo.to_ascii_lowercase();
        let db = self.lock();
        db.execute(
            "INSERT INTO bot_head_passes
                 (repo, pull, head, passed, reason, links, bugs, body, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(repo, pull, head) DO UPDATE SET
                 passed = ?4, reason = ?5, links = ?6, bugs = ?7, body = ?8, created_ms = ?9",
            params![
                repo,
                row.pull as i64,
                row.head,
                row.passed,
                row.reason,
                as_text(&row.links)?,
                as_text(&row.bugs)?,
                row.body,
                row.created_ms
            ],
        )?;
        db.execute(
            "DELETE FROM bot_head_passes
             WHERE repo = ?1 AND pull = ?2 AND head <> ?3 AND head NOT IN (
                 SELECT head FROM bot_head_passes WHERE repo = ?1 AND pull = ?2
                 ORDER BY created_ms DESC, rowid DESC LIMIT ?4)",
            params![repo, row.pull as i64, row.head, HEADS_KEPT],
        )?;
        Ok(())
    }

    pub fn keep_open_head_passes(&self, repo: &str, open: &[u64]) -> Result<(), StoreError> {
        self.lock().execute(
            "DELETE FROM bot_head_passes
             WHERE repo = ?1 AND pull NOT IN (SELECT value FROM json_each(?2))",
            params![repo.to_ascii_lowercase(), as_text(open)?],
        )?;
        Ok(())
    }

    pub fn head_pass(
        &self,
        repo: &str,
        pull: u64,
        head: &str,
    ) -> Result<Option<HeadPass>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT repo, pull, head, passed, reason, links, bugs, body, created_ms
                 FROM bot_head_passes WHERE repo = ?1 AND pull = ?2 AND head = ?3",
                params![repo.to_ascii_lowercase(), pull as i64, head],
                |r| {
                    Ok(HeadPass {
                        repo: r.get(0)?,
                        pull: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                        head: r.get(2)?,
                        passed: r.get(3)?,
                        reason: r.get(4)?,
                        links: numbers(5, &r.get::<_, String>(5)?)?,
                        bugs: numbers(6, &r.get::<_, String>(6)?)?,
                        body: r.get(7)?,
                        created_ms: r.get(8)?,
                    })
                },
            )
            .optional()?)
    }
}

#[cfg(test)]
#[path = "verify_pass_tests.rs"]
mod tests;
