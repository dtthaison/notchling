use super::ledger::BuildState;
use super::model::{ItemState, Scorecard};
use super::upgrades::{item_state, job, JobState, Row};
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub job: String,
    pub branch: String,
    pub head: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<Held>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<String>,
}

impl Base {
    pub fn note(&self) -> Option<String> {
        self.gone.as_deref().map(t::settings::checks_upgrades_gone)
    }
}

impl Row {
    pub fn ready(&self) -> bool {
        matches!(self.state, JobState::Filled | JobState::Landed)
    }

    pub fn busy(&self) -> bool {
        self.state == JobState::Running || self.to_judge()
    }

    pub fn join(&mut self, setup: Option<String>) {
        self.alone &= setup.is_none();
        self.setup = setup;
    }

    pub fn leave_setup(&mut self) {
        self.alone |= self.setup.take().is_some();
    }

    pub(super) fn drop_pull(&mut self) {
        if let Some(builder) = self.builder.as_mut() {
            builder.pull = None;
        }
        self.pull_url = None;
        self.changed_sets.clear();
    }

    pub fn pull(&self) -> Option<u64> {
        self.builder.as_ref().and_then(|b| b.pull)
    }

    pub fn holds(&self) -> &[Held] {
        self.base.as_ref().map_or(&[], |base| &base.holds)
    }

    pub fn held(&self) -> Option<Held> {
        let builder = self.builder.as_ref()?;
        Some(Held {
            job: self.job.clone(),
            branch: builder.branch.clone(),
            head: builder.head.clone()?,
        })
    }

    pub fn is(&self, held: &Held) -> bool {
        let head = self.builder.as_ref().and_then(|b| b.head.as_ref());
        self.job == held.job && head == Some(&held.head)
    }
}

fn setup_rows<'a>(rows: &'a [Row], project: &str, setup: &str) -> Vec<&'a Row> {
    rows.iter()
        .filter(|r| r.project == project && r.setup.as_deref() == Some(setup))
        .collect()
}

pub fn at_work<'a>(rows: impl IntoIterator<Item = &'a Row>, project: &str, setup: &str) -> bool {
    rows.into_iter()
        .any(|r| r.project == project && r.setup.as_deref() == Some(setup) && r.busy())
}

pub fn began_at<'a>(rows: &'a [Row], row: &'a Row) -> Option<&'a str> {
    let first = match row.holds().first() {
        Some(held) => rows
            .iter()
            .find(|r| r.project == row.project && r.is(held))?,
        None => row,
    };
    first.base.as_ref()?.commit.as_deref()
}

fn stands_on(row: &Row, other: &Row) -> bool {
    row.holds().iter().any(|held| other.is(held))
}

fn put_off<'a>(rows: &[&Row], row: &'a Row) -> Vec<&'a Held> {
    row.holds()
        .iter()
        .filter(|held| !rows.iter().any(|r| r.ready() && r.is(held)))
        .collect()
}

fn last<'a>(rows: &[&'a Row]) -> Option<&'a Row> {
    rows.iter()
        .filter(|row| !rows.iter().any(|later| stands_on(later, row)))
        .max_by_key(|row| row.builder.as_ref().map(|b| b.started_ms))
        .copied()
}

fn sound<'a>(rows: &[&'a Row]) -> Vec<&'a Row> {
    rows.iter()
        .filter(|row| row.ready() && put_off(rows, row).is_empty())
        .copied()
        .collect()
}

pub fn to_build_on<'a>(rows: &'a [Row], project: &str, setup: &str) -> Option<&'a Row> {
    last(&sound(&setup_rows(rows, project, setup)))
}

pub fn branch_row<'a>(rows: &'a [Row], project: &str, setup: &str) -> Option<&'a Row> {
    let of_setup = setup_rows(rows, project, setup);
    let ready: Vec<&Row> = of_setup.iter().filter(|r| r.ready()).copied().collect();
    last(&sound(&of_setup)).or_else(|| last(&ready))
}

pub fn pull_row<'a>(rows: &'a [Row], row: &'a Row) -> &'a Row {
    let Some(setup) = row.setup.as_deref() else {
        return row;
    };
    if !row.ready() {
        return branch_row(rows, &row.project, setup).unwrap_or(row);
    }
    let of_setup = setup_rows(rows, &row.project, setup);
    let with_it = |among: Vec<&'a Row>| -> Option<&'a Row> {
        let mut kept = among;
        kept.retain(|r| r.ready() && (r.job == row.job || stands_on(r, row)));
        last(&kept)
    };
    with_it(sound(&of_setup))
        .or_else(|| with_it(of_setup))
        .unwrap_or(row)
}

pub fn ready_on<'a>(rows: &'a [Row], row: &'a Row) -> Vec<&'a Row> {
    let mut found: Vec<&Row> = row
        .holds()
        .iter()
        .filter_map(|held| {
            rows.iter()
                .find(|r| r.project == row.project && r.ready() && r.is(held))
        })
        .collect();
    found.push(row);
    found
}

pub(super) fn lost<'a>(
    row: &Row,
    others: impl Iterator<Item = &'a Row> + Clone,
    after: &Scorecard,
) -> Option<String> {
    let still_ready = |held: &Held| {
        let mut others = others.clone();
        others.any(|r| r.project == row.project && r.ready() && r.is(held))
    };
    let missing = |held: &Held| {
        job(&held.job).is_some_and(|spec| item_state(spec, after) != ItemState::Present)
    };
    let gone = row.holds().iter().filter(|h| missing(h) && still_ready(h));
    let jobs: Vec<&str> = gone.map(|held| held.job.as_str()).collect();
    (!jobs.is_empty()).then(|| t::settings::checks_upgrades_lost(&jobs.join(", ")))
}

pub fn open_pulls<'a>(rows: &'a [Row], row: &'a Row) -> BTreeMap<u64, Vec<&'a str>> {
    let mut found: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
    let under = ready_on(rows, row).into_iter();
    for held in under.filter(|r| r.job != row.job && r.state == JobState::Filled) {
        if let Some(number) = held.pull() {
            found.entry(number).or_default().push(&held.job);
        }
    }
    found
}

pub fn also_holds(rows: &[Row], row: &Row) -> Option<String> {
    let (setup, builder) = row.setup.as_deref().zip(row.builder.as_ref())?;
    let gone = put_off(&setup_rows(rows, &row.project, setup), row);
    if !row.ready() || gone.is_empty() {
        return None;
    }
    let jobs: Vec<&str> = gone.iter().map(|held| held.job.as_str()).collect();
    let jobs = jobs.join(", ");
    Some(t::settings::checks_upgrades_also_holds(
        &builder.branch,
        &jobs,
    ))
}

pub fn stood_on(rows: &[Row], project: &str, branch: &str) -> bool {
    rows.iter().filter(|r| r.project == project).any(|row| {
        let own = row.builder.as_ref().filter(|b| b.branch == branch);
        let was_ready = own.is_some_and(|b| b.state == BuildState::Done);
        (row.setup.is_some() && was_ready) || row.holds().iter().any(|h| h.branch == branch)
    })
}

#[cfg(test)]
#[path = "setup_branch_tests.rs"]
mod setup_branch_tests;
