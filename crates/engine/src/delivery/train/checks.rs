use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Queued,
    Running,
    Success,
    Failure,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRun {
    pub name: String,
    pub state: CheckState,
    pub attempt: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Checks {
    Pending,
    Green,
    Failed(Vec<String>),
    TimedOut(Vec<String>),
}

pub(crate) fn rank(state: CheckState) -> u8 {
    match state {
        CheckState::Failure | CheckState::Cancelled => 0,
        CheckState::Queued | CheckState::Running => 1,
        CheckState::Success => 2,
    }
}

fn latest<'a>(name: &str, seen: &'a [CheckRun]) -> Option<&'a CheckRun> {
    seen.iter()
        .filter(|run| run.name == name)
        .max_by_key(|run| (run.attempt, Reverse(rank(run.state))))
}

pub fn judge(
    required: &[String],
    seen: &[CheckRun],
    elapsed_secs: u64,
    timeout_minutes: u32,
    retried: &[String],
) -> Checks {
    if required.is_empty() {
        return Checks::Failed(vec!["no required checks".to_string()]);
    }
    let mut failed = BTreeSet::new();
    let mut open = BTreeSet::new();
    for name in required {
        let state = latest(name, seen).map(|run| {
            if retried.contains(name) && run.attempt < 2 {
                CheckState::Running
            } else {
                run.state
            }
        });
        match state {
            Some(CheckState::Success) => {}
            Some(CheckState::Failure | CheckState::Cancelled) => {
                failed.insert(name.clone());
            }
            Some(CheckState::Queued | CheckState::Running) | None => {
                open.insert(name.clone());
            }
        }
    }
    if !failed.is_empty() {
        return Checks::Failed(failed.into_iter().collect());
    }
    if open.is_empty() {
        return Checks::Green;
    }
    if elapsed_secs >= u64::from(timeout_minutes) * 60 {
        return Checks::TimedOut(open.into_iter().collect());
    }
    Checks::Pending
}
