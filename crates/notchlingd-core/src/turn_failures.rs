use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use notchling_engine::sessions::{Agent, AgentGroup};

const MOVED_ON_MS: i64 = 5_000;

#[derive(Default)]
pub struct TurnFailures {
    rows: Mutex<BTreeMap<String, Failure>>,
}

struct Failure {
    why: String,
    at_ms: i64,
}

impl TurnFailures {
    fn rows(&self) -> MutexGuard<'_, BTreeMap<String, Failure>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn started(&self, row: &str) {
        self.rows().remove(row);
    }

    pub fn failed(&self, row: &str, why: &str, at_ms: i64) {
        let why = why.to_owned();
        self.rows().insert(row.to_owned(), Failure { why, at_ms });
    }

    pub fn of(&self, agent: &Agent) -> Option<String> {
        if agent.group == AgentGroup::Working {
            return None;
        }
        let rows = self.rows();
        let failure = rows.get(&agent.id)?;
        (agent.since_ms <= failure.at_ms.saturating_add(MOVED_ON_MS)).then(|| failure.why.clone())
    }
}

#[cfg(test)]
#[path = "turn_failures_tests.rs"]
mod tests;
