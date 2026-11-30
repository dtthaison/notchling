use rusqlite::params;
use serde::Serialize;

use super::proof::{CheckKind, CheckStep};
use super::{BotStore, StoreError};

#[derive(Clone, Copy)]
pub struct CheckKey<'a> {
    pub organization: &'a str,
    pub project: &'a str,
    pub item: &'a str,
    pub run: Option<&'a str>,
    pub sha: &'a str,
    pub attempt: u32,
    pub kinds: &'a [CheckKind],
}

#[derive(Clone, Debug, Serialize)]
pub struct CheckRow {
    pub kind: String,
    pub node: Option<String>,
    pub state: String,
    pub ms: Option<i64>,
    pub summary: Vec<CheckStep>,
    pub outputs: Vec<String>,
    pub job: Option<String>,
    pub attempt: u32,
}

impl BotStore {
    pub fn begin_checks(
        &self,
        key: CheckKey<'_>,
        target: Option<(&str, &str)>,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        for kind in key.kinds {
            let kind = kind.as_str();
            let id = format!("{}:{}:{kind}:{}", key.item, key.sha, key.attempt);
            let (node, job, state, started, ended) = match target {
                Some((node, job)) => (Some(node), Some(job), "queued", Some(now), None),
                None => (None, None, "no_machine", None, Some(now)),
            };
            tx.execute(
                "INSERT INTO bot_checks (id, organization, project, item, run, sha, kind,
                    attempt, node, job, state, started_ms, ended_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET node=excluded.node, job=excluded.job,
                    state=excluded.state, started_ms=excluded.started_ms, ended_ms=excluded.ended_ms
                 WHERE bot_checks.organization=excluded.organization AND bot_checks.state IN ('no_machine','lost')",
                params![id, key.organization, key.project, key.item, key.run, key.sha,
                    kind, key.attempt, node, job, state, started, ended],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn running_checks(&self, node: &str) -> Result<u32, StoreError> {
        Ok(self.lock().query_row(
            "SELECT COUNT(DISTINCT job) FROM bot_checks WHERE node=?1 AND state IN ('queued','running')",
            [node], |row| row.get(0),
        )?)
    }

    pub fn set_checks_running(&self, organization: &str, job: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_checks SET state='running' WHERE organization=?1 AND job=?2 AND state='queued'",
            params![organization, job],
        )?;
        Ok(())
    }

    pub fn finish_checks(
        &self,
        key: CheckKey<'_>,
        job: &str,
        state: impl Fn(CheckKind) -> &'static str,
        summary: &[CheckStep],
        outputs: &[String],
        now: i64,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        let summary = serde_json::to_string(summary).map_err(|e| StoreError::Db(e.to_string()))?;
        let outputs = serde_json::to_string(outputs).map_err(|e| StoreError::Db(e.to_string()))?;
        for kind in key.kinds {
            tx.execute(
                "UPDATE bot_checks SET state=?3, summary=?4, outputs=?5, ended_ms=?6
                 WHERE organization=?1 AND job=?2 AND kind=?7 AND state IN ('queued','running')",
                params![
                    key.organization,
                    job,
                    state(*kind),
                    summary,
                    outputs,
                    now,
                    kind.as_str()
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn checks(
        &self,
        organization: &str,
        item: &str,
        sha: Option<&str>,
        attempt: Option<u32>,
        limit: u32,
    ) -> Result<Vec<CheckRow>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(
            "SELECT kind, node, state, MAX(0, ended_ms-started_ms), summary, outputs, job, attempt
             FROM bot_checks WHERE organization=?1 AND item=?2 AND (?3 IS NULL OR sha=?3)
               AND (?4 IS NULL OR attempt=?4)
             ORDER BY COALESCE(started_ms,ended_ms) DESC, attempt DESC, kind LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![organization, item, sha, attempt, limit.min(200)],
            |row| {
                let text = |column| row.get::<_, Option<String>>(column);
                Ok(CheckRow {
                    kind: row.get(0)?,
                    node: row.get(1)?,
                    state: row.get(2)?,
                    ms: row.get(3)?,
                    summary: decode(text(4)?, 4)?,
                    outputs: decode(text(5)?, 5)?,
                    job: row.get(6)?,
                    attempt: row.get(7)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn decode<T: serde::de::DeserializeOwned + Default>(
    text: Option<String>,
    col: usize,
) -> rusqlite::Result<T> {
    text.map(|text| {
        serde_json::from_str(&text).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
        })
    })
    .transpose()
    .map(|value| value.unwrap_or_default())
}
