use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use notchling_engine::removed_sessions::Count;
use notchling_engine::sessions::{Agent, AgentGroup};

use crate::search_redact::mask;

const REASON_CHARS: usize = 300;
const REASON_LINES: usize = 8;
const SETTLES_MS: i64 = 5_000;

pub fn told_reason(why: &str) -> String {
    let masked = mask(why);
    let why = masked.trim();
    let long = why.char_indices().nth(REASON_CHARS);
    let tall = why.match_indices('\n').nth(REASON_LINES - 1);
    let cut = long.map(|(at, _)| at).into_iter();
    match cut.chain(tall.map(|(at, _)| at)).min() {
        Some(at) => format!("{}\u{2026}", why[..at].trim_end_matches('*').trim_end()),
        None => why.to_owned(),
    }
}

#[derive(Default)]
pub struct TurnFailures {
    rows: Mutex<BTreeMap<String, Failure>>,
}

struct Failure {
    why: String,
    at_ms: i64,
    counts: BTreeMap<&'static str, u64>,
    went_on: bool,
    looked_up: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LastTurn {
    Failed(String),
    WentOn,
}

pub struct Seen {
    pub row: String,
    pub count: Option<Count>,
    pub written_ms: i64,
}

impl Failure {
    fn is_past(&self, at_ms: i64) -> bool {
        at_ms > self.at_ms.saturating_add(SETTLES_MS)
    }

    fn counted(&mut self, count: Count, written_ms: i64) {
        let later = self.is_past(written_ms);
        match self.counts.get(count.store) {
            Some(own) if later => self.went_on |= *own != count.steps,
            _ => {
                self.counts.insert(count.store, count.steps);
            }
        }
    }

    fn went_on(&self, agent: &Agent) -> bool {
        if self.counts.is_empty() {
            return self.is_past(agent.since_ms);
        }
        self.went_on
    }
}

impl TurnFailures {
    fn rows(&self) -> MutexGuard<'_, BTreeMap<String, Failure>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn started(&self, row: &str) {
        self.rows().remove(row);
    }

    pub fn failed(&self, row: &str, why: &str, at_ms: i64) {
        let failure = Failure {
            why: why.to_owned(),
            at_ms,
            counts: BTreeMap::new(),
            went_on: false,
            looked_up: false,
        };
        self.rows().insert(row.to_owned(), failure);
    }

    pub fn unread(&self, now_ms: i64) -> Vec<String> {
        let mut rows = self.rows();
        let settled = |failure: &Failure| !failure.looked_up && failure.is_past(now_ms);
        let unread = rows.iter_mut().filter(|(_, failure)| settled(failure));
        unread
            .map(|(row, failure)| {
                failure.looked_up = true;
                row.clone()
            })
            .collect()
    }

    pub fn seen(&self, rows: impl IntoIterator<Item = Seen>) {
        let mut failures = self.rows();
        if failures.is_empty() {
            return;
        }
        for seen in rows {
            let count = seen.count.filter(|count| count.steps > 0);
            if let Some((failure, count)) = failures.get_mut(&seen.row).zip(count) {
                failure.counted(count, seen.written_ms);
            }
        }
    }

    pub fn last_turn(&self, agent: &Agent) -> Option<LastTurn> {
        let rows = self.rows();
        let failure = rows.get(&agent.id)?;
        if failure.went_on(agent) {
            return Some(LastTurn::WentOn);
        }
        let ended = agent.group != AgentGroup::Working;
        ended.then(|| LastTurn::Failed(failure.why.clone()))
    }

    pub fn of(&self, agent: &Agent) -> Option<String> {
        match self.last_turn(agent)? {
            LastTurn::Failed(why) => Some(why),
            LastTurn::WentOn => None,
        }
    }
}

#[cfg(test)]
#[path = "turn_failures_tests.rs"]
mod tests;
