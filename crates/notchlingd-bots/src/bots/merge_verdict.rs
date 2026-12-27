use notchling_work::delivery::train::gates::CHECK as OWN_GATE;
use notchling_work::github::{CheckSummary, Required, RunState};

pub const SILENT_MS: i64 = 600_000;
pub const RUNNING_MS: i64 = 3_600_000;

pub type Reports = Vec<(String, RunState)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact {
    RedRun,
    NeededPending,
    OtherPending,
    RedStatus,
    NothingReported,
    NeededSilent,
    ReportsCut,
    ListIncomplete,
    AllPassed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    NotPassedYet,
    NoneReported,
    NotAllReported,
    CannotTell,
    Passing,
    FailedAfterApproval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Plain {
    Yes,
    WhenSaid,
    No,
}

impl Plain {
    pub fn allows(self, card_said_passing: bool) -> bool {
        match self {
            Plain::Yes => true,
            Plain::WhenSaid => !card_said_passing,
            Plain::No => false,
        }
    }
}

const AT_ONCE: i64 = 0;
const APPROVE_ALL: bool = true;
const ONE_BY_ONE: bool = false;

type Rule = (Option<Says>, i64, bool, Plain);

fn rule(fact: Fact) -> Rule {
    use Fact::*;
    use Says::*;
    match fact {
        RedRun => (None, AT_ONCE, ONE_BY_ONE, Plain::No),
        NeededPending => (Some(NotPassedYet), RUNNING_MS, ONE_BY_ONE, Plain::No),
        OtherPending => (Some(NotPassedYet), RUNNING_MS, ONE_BY_ONE, Plain::Yes),
        RedStatus => (Some(NotPassedYet), AT_ONCE, ONE_BY_ONE, Plain::WhenSaid),
        NothingReported => (Some(NoneReported), SILENT_MS, ONE_BY_ONE, Plain::WhenSaid),
        NeededSilent => (Some(NotAllReported), SILENT_MS, ONE_BY_ONE, Plain::WhenSaid),
        ReportsCut => (Some(CannotTell), SILENT_MS, ONE_BY_ONE, Plain::No),
        ListIncomplete => (Some(CannotTell), SILENT_MS, ONE_BY_ONE, Plain::WhenSaid),
        AllPassed => (Some(Passing), AT_ONCE, APPROVE_ALL, Plain::Yes),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Passing,
    Running,
    Failing,
    Unreported,
    Partial,
}

impl Checks {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub checks: Checks,
    pub card: Option<Says>,
    pub plain: Plain,
}

#[derive(Clone, Debug, Default)]
pub struct Told {
    pub open: bool,
    pub named: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Demands {
    names: Vec<String>,
    complete: bool,
}

impl Demands {
    pub fn of(listed: Required, enforced: Required) -> Demands {
        let mut names = listed.names;
        names.extend(enforced.names);
        names.retain(|name| name != OWN_GATE);
        names.sort();
        names.dedup();
        Demands {
            names,
            complete: listed.complete && enforced.complete,
        }
    }

    fn counts(&self, name: &str) -> bool {
        !self.complete || self.names.is_empty() || self.names.iter().any(|wanted| wanted == name)
    }

    fn nothing_required(&self) -> bool {
        self.complete && self.names.is_empty()
    }

    fn red(&self, summary: &CheckSummary) -> Vec<String> {
        let mut names = in_state(&summary.runs, RunState::Failed);
        names.retain(|name| name != OWN_GATE && self.counts(name));
        names
    }

    pub fn needs_statuses(&self, summary: &CheckSummary) -> bool {
        self.red(summary).is_empty()
    }
}

fn reports(reported: &[(String, RunState)], name: &str) -> bool {
    reported.iter().any(|(by, _)| by == name)
}

fn in_state(reported: &[(String, RunState)], wanted: RunState) -> Vec<String> {
    let mut names: Vec<String> = reported
        .iter()
        .filter(|(_, state)| *state == wanted)
        .map(|(name, _)| name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn once(names: Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        if !kept.contains(&name) {
            kept.push(name);
        }
    }
    kept
}

fn sorted(mut reported: Reports, keep: impl Fn(&str) -> bool) -> Reports {
    reported.retain(|(name, _)| name != OWN_GATE && keep(name));
    reported.sort_by(|a, b| (&a.0, a.1 as u8).cmp(&(&b.0, b.1 as u8)));
    reported
}

#[derive(Clone, Debug)]
pub struct Known {
    facts: Vec<Fact>,
    reported: Reports,
    pub failing: Vec<String>,
    pub pending: Vec<String>,
    pub unmet: Vec<String>,
    pub red: Vec<String>,
}

impl Known {
    pub fn of(summary: &CheckSummary, statuses: Option<Reports>, demands: &Demands) -> Known {
        let cut = summary.truncated || statuses.is_none();
        let runs = sorted(summary.runs.clone(), |_| true);
        let statuses = sorted(statuses.unwrap_or_default(), |name| demands.counts(name));
        let mut failing = demands.red(summary);
        let mut red_statuses = in_state(&statuses, RunState::Failed);
        if demands.nothing_required() {
            failing = once([failing, std::mem::take(&mut red_statuses)].concat());
        }
        let running = in_state(&runs, RunState::Pending);
        let waiting = in_state(&statuses, RunState::Pending);
        let mut silent = demands.names.clone();
        silent.retain(|name| !reports(&runs, name) && !reports(&statuses, name));
        let may_feed = |name: &String| demands.counts(name) || !silent.is_empty();
        let needed = !waiting.is_empty() || running.iter().any(may_feed);
        let nothing = runs.is_empty() && statuses.is_empty();

        let holds = [
            (Fact::RedRun, !failing.is_empty()),
            (Fact::NeededPending, needed),
            (Fact::OtherPending, !running.is_empty() && !needed),
            (Fact::RedStatus, !red_statuses.is_empty()),
            (Fact::NothingReported, !cut && nothing),
            (Fact::NeededSilent, !cut && !silent.is_empty()),
            (Fact::ReportsCut, cut),
            (Fact::ListIncomplete, !demands.complete),
        ];
        let mut facts: Vec<Fact> = holds
            .into_iter()
            .filter_map(|(fact, holds)| holds.then_some(fact))
            .collect();
        if facts.is_empty() {
            facts.push(Fact::AllPassed);
        }
        if cut {
            silent.clear();
        }
        let pending = once([running, waiting].concat());
        Known {
            facts,
            red: once([failing.clone(), red_statuses.clone()].concat()),
            failing,
            unmet: once([pending.clone(), red_statuses, silent].concat()),
            pending,
            reported: [runs, statuses].concat(),
        }
    }

    pub fn cut(&self) -> bool {
        self.facts.contains(&Fact::ReportsCut)
    }

    pub fn verdict(&self, quiet_ms: i64, told: &Told) -> Verdict {
        let known_to_user = self.pending.iter().all(|name| told.named.contains(name));
        let rules: Vec<Rule> = self.facts.iter().map(|fact| rule(*fact)).collect();
        let says = rules.first().and_then(|(says, ..)| *says);
        let after = rules
            .iter()
            .map(|(_, after, ..)| *after)
            .map(|after| match after {
                RUNNING_MS if known_to_user => AT_ONCE,
                after => after,
            })
            .max();
        let approve_all = rules.iter().all(|(_, _, all, _)| *all);
        let plain = rules.iter().map(|(.., plain)| *plain).max();
        let waited = after.is_some_and(|after| quiet_ms >= after);
        let card = says.filter(|_| waited || (told.open && known_to_user));
        let checks = match card {
            Some(_) if approve_all => Checks::Passing,
            Some(Says::NoneReported) => Checks::Unreported,
            Some(_) => Checks::Partial,
            None if says.is_none() => Checks::Failing,
            None => Checks::Running,
        };
        Verdict {
            checks,
            card,
            plain: plain.unwrap_or(Plain::No),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Quiet {
    since: i64,
    seen: Option<Reports>,
}

impl Quiet {
    pub fn from(since: i64) -> Quiet {
        Quiet { since, seen: None }
    }

    pub fn after(&self, known: &Known, now: i64) -> Quiet {
        let same = self
            .seen
            .as_ref()
            .is_none_or(|seen| *seen == known.reported);
        Quiet {
            since: if same { self.since } else { now },
            seen: Some(known.reported.clone()),
        }
    }

    pub fn for_ms(&self, now: i64) -> i64 {
        now - self.since
    }
}

#[cfg(test)]
#[path = "merge_table_tests.rs"]
mod table_tests;
