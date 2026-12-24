use super::checks::{CheckRun, CheckState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const QUIET: u64 = 10 * 60;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub runs: Vec<CheckRun>,
    pub again: BTreeSet<String>,
    pub posted: BTreeMap<String, u64>,
    pub busy: bool,
    pub last_id: u64,
    pub last_done: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub passed: Vec<String>,
    pub failed: Vec<String>,
    pub cancelled: Vec<String>,
    pub moving: Vec<String>,
    pub absent: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ground {
    pub mark: u64,
    pub failed: Vec<String>,
    pub unsure: Vec<String>,
}

impl Look {
    pub fn of(&self, names: &[String]) -> Outcome {
        let mut found = Outcome::default();
        for name in names {
            let run = self.runs.iter().find(|run| run.name == *name);
            let list = match run.map(|run| run.state) {
                Some(CheckState::Success) => &mut found.passed,
                Some(CheckState::Failure) => &mut found.failed,
                Some(CheckState::Cancelled) => &mut found.cancelled,
                Some(CheckState::Queued | CheckState::Running) => &mut found.moving,
                None => &mut found.absent,
            };
            list.push(name.clone());
        }
        found
    }

    fn posted_before(&self, name: &str, since: u64) -> bool {
        !self.again.contains(name) && self.posted.get(name).is_some_and(|at| *at < since)
    }

    pub fn settled(&self, names: &[String], since: u64, now: u64) -> Option<Outcome> {
        let found = self.of(names);
        let quiet = now.saturating_sub(since.max(self.last_done)) >= QUIET;
        let missing =
            !found.absent.is_empty() || names.iter().any(|name| self.posted_before(name, since));
        let more_may_come = missing && (self.busy || !quiet);
        (found.moving.is_empty() && !more_may_come).then_some(found)
    }
}

impl Ground {
    pub fn new(mark: u64, base: Outcome) -> Ground {
        let Outcome {
            failed,
            mut cancelled,
            moving,
            absent,
            ..
        } = base;
        cancelled.extend(moving);
        cancelled.extend(absent);
        Ground {
            mark,
            failed,
            unsure: cancelled,
        }
    }
}
