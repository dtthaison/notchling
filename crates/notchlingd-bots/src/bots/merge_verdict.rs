use notchling_work::delivery::train::gates::CHECK as OWN_GATE;
use notchling_work::github::{CheckSummary, RunState};

pub const GRACE_MS: i64 = 600_000;

pub type Reports = Vec<(String, RunState)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Passing,
    Running,
    Failing,
    Unreported,
    Partial,
}

#[derive(Clone, Debug, Default)]
pub struct Demands {
    pub listed: Vec<String>,
    pub enforced: Option<Vec<String>>,
}

impl Demands {
    fn names(&self) -> impl Iterator<Item = &String> {
        let enforced = self.enforced.iter().flatten();
        self.listed
            .iter()
            .chain(enforced.filter(|name| !self.listed.contains(name)))
            .filter(|name| name.as_str() != OWN_GATE)
    }

    fn decide(&self, name: &str) -> bool {
        self.enforced.is_none()
            || self.names().next().is_none()
            || self.names().any(|wanted| wanted == name)
    }
}

#[derive(Clone, Debug)]
pub struct Quiet {
    since: i64,
    runs: Option<Reports>,
}

impl Quiet {
    pub fn from(since: i64) -> Quiet {
        Quiet { since, runs: None }
    }

    pub fn after(&self, summary: &CheckSummary, now: i64) -> Quiet {
        let mut runs: Reports = others(summary).cloned().collect();
        runs.sort_by(|a, b| (&a.0, a.1 as u8).cmp(&(&b.0, b.1 as u8)));
        let same = self.runs.as_ref().is_none_or(|held| *held == runs);
        let since = if same && !pending(summary) {
            self.since
        } else {
            now
        };
        Quiet {
            since,
            runs: Some(runs),
        }
    }

    pub fn for_ms(&self, now: i64) -> i64 {
        now - self.since
    }
}

fn others(summary: &CheckSummary) -> impl Iterator<Item = &(String, RunState)> {
    summary.runs.iter().filter(|(name, _)| name != OWN_GATE)
}

fn pending(summary: &CheckSummary) -> bool {
    others(summary).any(|(_, state)| *state == RunState::Pending)
}

fn met(reports: &[(String, RunState)], name: &str) -> Option<bool> {
    let mut states = reports
        .iter()
        .filter(|(reported, _)| reported == name)
        .map(|(_, state)| *state == RunState::Passed)
        .peekable();
    states.peek()?;
    Some(states.all(|passed| passed))
}

pub fn needs_statuses(summary: &CheckSummary, demands: &Demands) -> bool {
    !pending(summary)
        && failed_names(summary, demands).is_empty()
        && demands
            .names()
            .any(|name| met(&summary.runs, name).is_none())
}

pub fn failed_names(summary: &CheckSummary, demands: &Demands) -> Vec<String> {
    let mut names: Vec<String> = others(summary)
        .filter(|(name, state)| *state == RunState::Failed && demands.decide(name))
        .map(|(name, _)| name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn red_statuses(
    summary: &CheckSummary,
    statuses: &[(String, RunState)],
    demands: &Demands,
) -> Vec<String> {
    demands
        .names()
        .filter(|name| met(&summary.runs, name).is_none())
        .filter(|name| {
            statuses
                .iter()
                .any(|(reported, state)| reported == *name && *state == RunState::Failed)
        })
        .cloned()
        .collect()
}

impl Checks {
    pub fn of(
        summary: &CheckSummary,
        statuses: &[(String, RunState)],
        demands: &Demands,
        quiet_ms: i64,
    ) -> Checks {
        let after_grace = |late: Checks| {
            if quiet_ms >= GRACE_MS {
                late
            } else {
                Checks::Running
            }
        };
        if !failed_names(summary, demands).is_empty() {
            return Checks::Failing;
        }
        if pending(summary) {
            return Checks::Running;
        }
        if summary.truncated {
            return after_grace(Checks::Partial);
        }
        let none_reported = others(summary).next().is_none();
        let unmet = demands
            .names()
            .filter(|name| met(&summary.runs, name).or_else(|| met(statuses, name)) != Some(true))
            .count();
        let asks_someone = demands.names().next().is_some();
        if unmet == 0 && (asks_someone || !none_reported) {
            Checks::Passing
        } else if unmet > 0 && red_statuses(summary, statuses, demands).len() == unmet {
            Checks::Partial
        } else if none_reported {
            after_grace(Checks::Unreported)
        } else {
            after_grace(Checks::Partial)
        }
    }

    pub fn cards(self) -> bool {
        matches!(self, Checks::Passing | Checks::Unreported | Checks::Partial)
    }

    pub fn word(self) -> &'static str {
        match self {
            Checks::Passing => "passing",
            Checks::Running => "running",
            Checks::Failing => "failing",
            Checks::Unreported => "unreported",
            Checks::Partial => "partial",
        }
    }
}
