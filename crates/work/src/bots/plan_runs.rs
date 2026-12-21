use rusqlite::params;

use super::store::{BotStore, StoreError};

pub const KEY_PREFIX: &str = "plan:";

pub fn run_key(item: &str, attempt: i64) -> String {
    format!("{KEY_PREFIX}{item}:{attempt}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attempts {
    pub ended: i64,
    pub failed: i64,
}

impl BotStore {
    pub fn plan_attempts(&self, item: &str) -> Result<Attempts, StoreError> {
        let prefix = format!("{KEY_PREFIX}{item}:");
        let db = self.lock();
        let (ended, failed): (i64, Option<i64>) = db.query_row(
            "SELECT COUNT(*), SUM(outcome = 'failed') FROM bot_runs
             WHERE substr(idem_key, 1, length(?1)) = ?1 AND ended_ms IS NOT NULL",
            params![prefix],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Attempts {
            ended,
            failed: failed.unwrap_or(0),
        })
    }

    pub fn plan_runs_since(&self, project: &str, since: i64) -> Result<u32, StoreError> {
        let owner = format!("{project}:");
        let count: i64 = self.lock().query_row(
            "SELECT COUNT(*) FROM bot_runs
             WHERE substr(idem_key, 1, length(?1)) = ?1
               AND substr(trigger_id, 1, length(?2)) = ?2
               AND started_ms >= ?3
               AND COALESCE(outcome, '') != 'offline'",
            params![KEY_PREFIX, owner, since],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::{Outcome, Run};

    fn run(id: &str, key: &str, project: &str, at: i64) -> Run {
        Run {
            id: id.into(),
            item: Some("w-1".into()),
            trigger: Some(format!("{project}:planner:plan:queued")),
            machine: "local".into(),
            tool: "claude".into(),
            model: String::new(),
            idem_key: key.into(),
            started: at,
            ended: None,
            outcome: None,
        }
    }

    #[test]
    fn only_ended_runs_count_and_failed_ones_are_told_apart() {
        let store = BotStore::in_memory_for_tests();
        store
            .start_run(&run("a", &run_key("w-1", 0), "p", 10))
            .unwrap();
        assert_eq!(store.plan_attempts("w-1").unwrap(), Attempts::default());
        store.end_run("a", 20, Outcome::Failed).unwrap();
        store
            .start_run(&run("b", &run_key("w-1", 1), "p", 30))
            .unwrap();
        store.end_run("b", 40, Outcome::Interrupted).unwrap();
        store
            .start_run(&run("c", &run_key("w-1", 2), "p", 50))
            .unwrap();
        let got = store.plan_attempts("w-1").unwrap();
        assert_eq!(
            got,
            Attempts {
                ended: 2,
                failed: 1
            }
        );
        assert_eq!(store.plan_attempts("w-10").unwrap(), Attempts::default());
    }

    #[test]
    fn runs_since_counts_one_project() {
        let store = BotStore::in_memory_for_tests();
        store
            .start_run(&run("a", &run_key("w-1", 0), "p", 10))
            .unwrap();
        store
            .start_run(&run("b", &run_key("w-2", 0), "p", 90))
            .unwrap();
        store
            .start_run(&run("c", &run_key("w-3", 0), "q", 90))
            .unwrap();
        assert_eq!(store.plan_runs_since("p", 50).unwrap(), 1);
        assert_eq!(store.plan_runs_since("p", 0).unwrap(), 2);
        assert_eq!(store.plan_runs_since("q", 0).unwrap(), 1);
    }
}
