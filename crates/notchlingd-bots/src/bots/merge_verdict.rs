use notchling_work::delivery::train::gates::CHECK as OWN_GATE;
use notchling_work::github::{CheckSummary, RunState};

pub const GRACE_MS: i64 = 600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Passing,
    Running,
    Failing,
    Unreported,
    Partial,
}

fn demanded(required: &[String]) -> impl Iterator<Item = &String> {
    required.iter().filter(|name| name.as_str() != OWN_GATE)
}

fn states<'a>(summary: &'a CheckSummary, name: &'a str) -> impl Iterator<Item = RunState> + 'a {
    summary
        .runs
        .iter()
        .filter(move |(ran, _)| ran == name)
        .map(|(_, state)| *state)
}

impl Checks {
    pub fn of(summary: &CheckSummary, required: &[String], quiet_ms: i64) -> Checks {
        let after_grace = |late: Checks| {
            if quiet_ms >= GRACE_MS {
                late
            } else {
                Checks::Running
            }
        };
        let elsewhere = summary.pending > summary.approval_pending;
        let none_reported = summary.total <= summary.gate.max(summary.approval_pending);
        if demanded(required).next().is_none() {
            return if summary.failed > 0 {
                Checks::Failing
            } else if elsewhere {
                Checks::Running
            } else if none_reported {
                after_grace(Checks::Unreported)
            } else if summary.green_besides_approval() {
                Checks::Passing
            } else {
                after_grace(Checks::Partial)
            };
        }
        let any =
            |state: RunState| demanded(required).any(|n| states(summary, n).any(|s| s == state));
        let passed = |name: &String| {
            states(summary, name).next().is_some()
                && states(summary, name).all(|s| s == RunState::Passed)
        };
        if any(RunState::Failed) {
            Checks::Failing
        } else if demanded(required).all(passed) {
            Checks::Passing
        } else if any(RunState::Pending) || elsewhere {
            Checks::Running
        } else if none_reported {
            after_grace(Checks::Unreported)
        } else {
            after_grace(Checks::Partial)
        }
    }

    pub fn failed_names(summary: &CheckSummary, required: &[String]) -> Vec<String> {
        if demanded(required).next().is_none() {
            return summary.failing.clone();
        }
        demanded(required)
            .filter(|name| states(summary, name).any(|s| s == RunState::Failed))
            .cloned()
            .collect()
    }

    pub fn cards(self) -> bool {
        matches!(self, Checks::Passing | Checks::Unreported | Checks::Partial)
    }

    pub fn word(self) -> &'static str {
        match self {
            Checks::Passing => "passing",
            Checks::Running => "running",
            Checks::Failing => "failing",
            Checks::Unreported | Checks::Partial => "unreported",
        }
    }
}
