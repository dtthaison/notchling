use rusqlite::{params, Connection, TransactionBehavior};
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
    ) -> Result<bool, StoreError> {
        self.begin(key, target, true, now)
    }

    pub fn begin_checks_here(
        &self,
        key: CheckKey<'_>,
        place: &str,
        job: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.begin(key, Some((place, job)), false, now)
    }

    fn begin(
        &self,
        key: CheckKey<'_>,
        target: Option<(&str, &str)>,
        marked: bool,
        now: i64,
    ) -> Result<bool, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((node, _)) = target.filter(|_| marked) {
            let running = active_checks(&tx, node)? + held_checks(&tx, node, now)?;
            let available = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM bot_marks
                 WHERE organization=?1 AND node=?2 AND kind='checks' AND at_once>?3)",
                params![key.organization, node, running],
                |row| row.get::<_, bool>(0),
            )?;
            if !available {
                return Ok(false);
            }
        }
        for kind in key.kinds {
            let kind = kind.as_str();
            let id = format!("{}:{}:{kind}:{}", key.item, key.sha, key.attempt);
            let (node, job, state, started, ended) = match target {
                Some((node, job)) => (Some(node), Some(job), "queued", Some(now), None),
                None => (None, None, "no_machine", None, Some(now)),
            };
            let changed = tx.execute(
                "INSERT INTO bot_checks (id, organization, project, item, run, sha, kind,
                    attempt, node, job, state, started_ms, ended_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET node=excluded.node, job=excluded.job,
                    state=excluded.state, started_ms=excluded.started_ms, ended_ms=excluded.ended_ms,
                    summary=NULL, outputs=NULL
                 WHERE bot_checks.organization=excluded.organization
                   AND (bot_checks.state IN ('no_machine','lost')
                        OR (excluded.state='queued' AND bot_checks.state NOT IN ('queued','running')))",
                params![id, key.organization, key.project, key.item, key.run, key.sha,
                    kind, key.attempt, node, job, state, started, ended],
            )?;
            if changed == 0 && target.is_some() {
                return Ok(false);
            }
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn running_checks(&self, node: &str) -> Result<u32, StoreError> {
        Ok(active_checks(&self.lock(), node)?)
    }

    pub fn busy_checks(&self, node: &str, now: i64) -> Result<u32, StoreError> {
        let db = self.lock();
        Ok(active_checks(&db, node)? + held_checks(&db, node, now)?)
    }

    pub fn hold_checks(
        &self,
        node: &str,
        job: &str,
        now: i64,
        until_ms: i64,
    ) -> Result<(), StoreError> {
        let db = self.lock();
        db.execute(
            "DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1
             AND CAST(value AS INTEGER) <= ?2",
            params![HOLD_PREFIX, now],
        )?;
        db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![format!("{HOLD_PREFIX}{node}:{job}"), until_ms.to_string()],
        )?;
        Ok(())
    }

    pub fn held_jobs(&self, now: i64) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT key FROM meta WHERE substr(key, 1, length(?1)) = ?1
             AND CAST(value AS INTEGER) > ?2 ORDER BY key",
        )?;
        let keys = query.query_map(params![HOLD_PREFIX, now], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for key in keys {
            let key = key?;
            if let Some((node, job)) = key
                .strip_prefix(HOLD_PREFIX)
                .and_then(|rest| rest.rsplit_once(':'))
            {
                out.push((node.to_string(), job.to_string()));
            }
        }
        Ok(out)
    }

    pub fn free_hold(&self, node: &str, job: &str) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "DELETE FROM meta WHERE key = ?1",
            params![format!("{HOLD_PREFIX}{node}:{job}")],
        )? == 1)
    }

    pub fn lose_open_checks(&self, now: i64) -> Result<usize, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_checks SET state='lost', ended_ms=?1 WHERE state IN ('queued','running')",
            [now],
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

const HOLD_PREFIX: &str = "bots.checks.hold:";

fn held_checks(db: &Connection, node: &str, now: i64) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT COUNT(*) FROM meta WHERE substr(key, 1, length(?1)) = ?1
         AND CAST(value AS INTEGER) > ?2",
        params![format!("{HOLD_PREFIX}{node}:"), now],
        |row| row.get(0),
    )
}

fn active_checks(db: &Connection, node: &str) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT COUNT(DISTINCT job) FROM bot_checks WHERE node=?1 AND state IN ('queued','running')",
        [node],
        |row| row.get(0),
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::marks::{Mark, MarkKind};

    fn key(item: &str) -> CheckKey<'_> {
        CheckKey {
            organization: "org",
            project: "p",
            item,
            run: None,
            sha: "head",
            attempt: 1,
            kinds: &[CheckKind::Full, CheckKind::Flutter],
        }
    }

    fn marked_store() -> BotStore {
        let store = BotStore::in_memory_for_tests();
        store
            .set_mark(
                "org",
                &Mark {
                    node: "worker".into(),
                    kind: MarkKind::Checks,
                    at_once: 1,
                },
                true,
                1,
            )
            .unwrap();
        store
    }

    #[test]
    fn a_freed_hold_gives_its_place_back_before_its_deadline() {
        let store = marked_store();
        store.hold_checks("worker", "one", 20, 500).unwrap();
        store.hold_checks("other", "two", 20, 30).unwrap();
        assert_eq!(
            store.held_jobs(100).unwrap(),
            vec![("worker".to_string(), "one".to_string())]
        );
        assert!(store.free_hold("worker", "one").unwrap());
        assert!(!store.free_hold("worker", "one").unwrap());
        assert_eq!(store.busy_checks("worker", 100).unwrap(), 0);
        assert!(store.held_jobs(100).unwrap().is_empty());
    }

    #[test]
    fn a_held_job_keeps_its_place_until_its_deadline() {
        let store = marked_store();
        store
            .begin_checks(key("first"), Some(("worker", "one")), 10)
            .unwrap();
        store
            .finish_checks(key("first"), "one", |_| "lost", &[], &[], 20)
            .unwrap();
        store.hold_checks("worker", "one", 20, 500).unwrap();
        assert_eq!(store.running_checks("worker").unwrap(), 0);
        assert_eq!(store.busy_checks("worker", 499).unwrap(), 1);
        assert_eq!(store.busy_checks("other", 499).unwrap(), 0);
        assert!(!store
            .begin_checks(key("second"), Some(("worker", "two")), 499)
            .unwrap());
        assert_eq!(store.busy_checks("worker", 500).unwrap(), 0);
        assert!(store
            .begin_checks(key("second"), Some(("worker", "two")), 500)
            .unwrap());
    }

    #[test]
    fn a_check_on_this_mac_needs_no_mark_but_never_takes_a_running_row() {
        let store = BotStore::in_memory_for_tests();
        store.begin_checks(key("first"), None, 10).unwrap();
        assert!(store
            .begin_checks_here(key("first"), "this Mac", "one", 11)
            .unwrap());
        let rows = store.checks("org", "first", None, None, 10).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.state == "queued"));
        assert_eq!(rows[0].node.as_deref(), Some("this Mac"));
        assert!(!store
            .begin_checks_here(key("first"), "this Mac", "two", 12)
            .unwrap());
    }

    #[test]
    fn check_reservation_rechecks_capacity_before_inserting_a_job() {
        let store = marked_store();
        assert_eq!(store.running_checks("worker").unwrap(), 0);
        store
            .begin_checks(key("first"), Some(("worker", "one")), 10)
            .unwrap();
        store
            .begin_checks(key("second"), Some(("worker", "two")), 11)
            .unwrap();
        assert_eq!(store.running_checks("worker").unwrap(), 1);
        assert!(store
            .checks("org", "second", None, None, 10)
            .unwrap()
            .is_empty());
        store
            .finish_checks(key("first"), "one", |_| "passed", &[], &[], 20)
            .unwrap();
        store
            .begin_checks(key("second"), Some(("worker", "two")), 21)
            .unwrap();
        assert_eq!(store.running_checks("worker").unwrap(), 1);
        assert_eq!(
            store.checks("org", "second", None, None, 10).unwrap().len(),
            2
        );
    }

    #[test]
    fn startup_reconcile_loses_open_checks_and_frees_worker_slots() {
        let store = marked_store();
        store
            .set_mark(
                "org",
                &Mark {
                    node: "worker".into(),
                    kind: MarkKind::Checks,
                    at_once: 2,
                },
                true,
                1,
            )
            .unwrap();
        for item in ["done", "queued", "running"] {
            store
                .begin_checks(key(item), Some(("worker", item)), 10)
                .unwrap();
            if item == "done" {
                store
                    .finish_checks(key(item), item, |_| "passed", &[], &[], 20)
                    .unwrap();
            }
        }
        store.set_checks_running("org", "running").unwrap();
        store.begin_checks(key("waiting"), None, 25).unwrap();
        assert_eq!(store.running_checks("worker").unwrap(), 2);
        assert_eq!(store.lose_open_checks(30).unwrap(), 4);
        assert_eq!(store.lose_open_checks(40).unwrap(), 0);
        assert_eq!(store.running_checks("worker").unwrap(), 0);
        for (item, state, elapsed) in [
            ("done", "passed", Some(10)),
            ("queued", "lost", Some(20)),
            ("running", "lost", Some(20)),
            ("waiting", "no_machine", None),
        ] {
            let rows = store.checks("org", item, None, None, 10).unwrap();
            assert_eq!(rows.len(), 2);
            assert!(rows
                .iter()
                .all(|row| row.state == state && row.ms == elapsed));
        }
    }
}
