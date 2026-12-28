use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use notchling_engine::sessions::{Agent, AgentGroup};

use crate::search_redact::mask;

const REASON_CHARS: usize = 300;
const REASON_LINES: usize = 8;

pub fn told_reason(why: &str) -> String {
    let why = mask(why);
    let long = why.char_indices().nth(REASON_CHARS);
    let tall = why.match_indices('\n').nth(REASON_LINES - 1);
    let cut = long.map(|(at, _)| at).into_iter();
    match cut.chain(tall.map(|(at, _)| at)).min() {
        Some(at) => format!("{}\u{2026}", why[..at].trim_end_matches('*').trim_end()),
        None => why,
    }
}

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
        (!agent.moved_on_after(failure.at_ms)).then(|| failure.why.clone())
    }
}

#[cfg(test)]
#[path = "turn_failures_tests.rs"]
mod tests;
