use super::super::ledger::Builder;
use super::{at_work, row_id, JobState, Jobs, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Kept {
    pub branch: String,
    pub folder: String,
}

impl From<&Builder> for Kept {
    fn from(builder: &Builder) -> Kept {
        Kept {
            branch: builder.branch.clone(),
            folder: builder.folder.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Folded {
    pub settled: Vec<Row>,
    pub replaced: Vec<Row>,
}

impl Row {
    pub fn place(&self) -> Option<Kept> {
        self.builder.as_ref().map(Kept::from)
    }

    pub fn stays_put<'a>(&self, rows: impl IntoIterator<Item = &'a Row>) -> bool {
        let setup = self.setup.as_deref();
        self.busy() || setup.is_some_and(|setup| at_work(rows, &self.project, setup))
    }

    fn worth_keeping(&self, left: &dyn Fn(&Kept) -> bool) -> bool {
        self.ready()
            || self.state == JobState::Declined
            || !self.also.is_empty()
            || self.place().is_some_and(|place| left(&place))
    }

    fn moved_to(mut self, project: String) -> Row {
        self.project = project;
        self.card = None;
        if self.state == JobState::Asked {
            self.state = JobState::Unfilled;
        }
        self
    }

    fn take_places(&mut self, other: Row, left: &dyn Fn(&Kept) -> bool) {
        let own = self.place();
        let place = other.place().filter(|place| left(place));
        for kept in other.also.into_iter().chain(place) {
            if own.as_ref() != Some(&kept) && !self.also.contains(&kept) {
                self.also.push(kept);
            }
        }
    }
}

impl Jobs {
    pub fn fold(
        &self,
        home_of: &dyn Fn(&Row) -> Option<String>,
        left: &dyn Fn(&Kept) -> bool,
    ) -> Result<Folded, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let moving: Vec<(String, String)> = rows
            .iter()
            .filter(|(_, row)| !row.stays_put(rows.values()))
            .filter_map(|(id, row)| Some((id.clone(), home_of(row)?)))
            .collect();
        let mut folded = Folded::default();
        for (id, project) in moving {
            if let Some(row) = rows.remove(&id) {
                fold_row(&mut rows, row, project, left, &mut folded);
            }
        }
        if !folded.settled.is_empty() {
            self.write(&rows)?;
        }
        Ok(folded)
    }
}

fn fold_row(
    rows: &mut BTreeMap<String, Row>,
    row: Row,
    project: String,
    left: &dyn Fn(&Kept) -> bool,
    folded: &mut Folded,
) {
    let (own_id, home_id) = (row_id(&row.project, &row.job), row_id(&project, &row.job));
    let keep = row.worth_keeping(left);
    match rows.remove(&home_id) {
        Some(home) if home.busy() => {
            rows.insert(home_id, home);
            if keep {
                rows.insert(own_id, row);
                return;
            }
            folded.settled.push(row);
        }
        Some(home) if row.ready() && !home.ready() => {
            folded.settled.push(row.clone());
            folded.replaced.push(home.clone());
            let mut row = row.moved_to(project);
            row.take_places(home, left);
            rows.insert(home_id, row);
        }
        Some(mut home) => {
            folded.settled.push(row.clone());
            home.take_places(row, left);
            rows.insert(home_id, home);
        }
        None => {
            folded.settled.push(row.clone());
            if keep {
                rows.insert(home_id, row.moved_to(project));
            }
        }
    }
}

#[cfg(test)]
#[path = "upgrades_fold_tests.rs"]
mod tests;
