use super::{row_id, JobState, Jobs, Row};

impl Jobs {
    pub fn fold(&self, home_of: &dyn Fn(&Row) -> Option<String>) -> Result<Vec<Row>, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let moving: Vec<(String, String)> = rows
            .iter()
            .filter_map(|(id, row)| Some((id.clone(), home_of(row)?)))
            .collect();
        let mut dropped = Vec::new();
        let mut moved = false;
        for (id, project) in moving {
            let Some(mut row) = rows.remove(&id) else {
                continue;
            };
            let busy = row.state == JobState::Running || row.to_judge();
            let empty = matches!(
                row.state,
                JobState::Asked | JobState::Unfilled | JobState::Failed
            );
            let home = row_id(&project, &row.job);
            if busy || (!empty && rows.contains_key(&home)) {
                rows.insert(id, row);
            } else if empty {
                dropped.push(row);
            } else {
                row.project = project;
                rows.insert(home, row);
                moved = true;
            }
        }
        if moved || !dropped.is_empty() {
            self.write(&rows)?;
        }
        Ok(dropped)
    }
}
