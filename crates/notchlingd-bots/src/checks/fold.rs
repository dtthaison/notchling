use crate::checks_asks::setup_queue::QueueState;
use crate::checks_asks::ChecksAsks;
use crate::checks_inherit::gone;
use crate::checks_mistakes_build::WORKTREES;
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use crate::checks_upgrades::pull::pull_card_id;
use crate::checks_upgrades::{card_id, clear_attempt};
use crate::inbox_ops::InboxOps;
use notchling_engine::delegate::build_target;
use notchling_work::checks::repo::main_root;
use notchling_work::checks::upgrades::{JobState, Row};
use std::path::{Path, PathBuf};

pub fn project_of_worktree(path: &str) -> Option<String> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        return None;
    }
    let real = std::fs::canonicalize(folder).ok()?;
    let project = project_root(&real);
    (project != real).then(|| project.display().to_string())
}

fn home_of(row: &Row) -> Option<String> {
    project_of_worktree(&row.project).or_else(|| {
        let left = &row.builder.as_ref()?.folder;
        gone(&row.project)
            .then(|| project_of_worktree(left))
            .flatten()
    })
}

impl ChecksAsks {
    pub(crate) fn fold_worktrees(&self, inbox: &InboxOps) {
        self.fold_offers(inbox);
        self.checks.fold_allowed();
        self.fold_upgrades(inbox);
    }

    fn fold_offers(&self, inbox: &InboxOps) {
        let book = self.checks.offers.book();
        let offered: Vec<(String, String)> = book
            .offered
            .iter()
            .filter(|(folder, _)| project_of_worktree(folder).is_some())
            .map(|(folder, mark)| (folder.clone(), mark.item.clone()))
            .collect();
        let declined: Vec<(String, String)> = book
            .declined
            .keys()
            .filter_map(|folder| Some((folder.clone(), project_of_worktree(folder)?)))
            .collect();
        if offered.is_empty() && declined.is_empty() {
            return;
        }
        for (_, item) in &offered {
            inbox.withdraw(item);
        }
        self.checks.offers.change(|b| {
            for (folder, _) in &offered {
                b.offered.remove(folder);
            }
            for (folder, project) in &declined {
                let Some(mark) = b.declined.remove(folder) else {
                    continue;
                };
                if !b.offered.contains_key(project) {
                    b.declined.entry(project.clone()).or_insert(mark);
                }
            }
        });
    }

    fn fold_upgrades(&self, inbox: &InboxOps) {
        let Some(jobs) = self.checks.upgrades.jobs.clone() else {
            return;
        };
        if let Some(queue) = &self.checks.upgrades.setup_queue {
            for row in queue.waiting(None).unwrap_or_default() {
                let waits = row.state != QueueState::Started;
                if waits && project_of_worktree(&row.project).is_some() {
                    let _ = queue.remove(&row.project, &row.job);
                }
            }
        }
        let before = jobs.rows(None);
        let stale: Vec<&Row> = before.iter().filter(|row| home_of(row).is_some()).collect();
        if stale.is_empty() {
            return;
        }
        let Ok(dropped) = jobs.fold(&home_of) else {
            return;
        };
        for row in stale {
            inbox.withdraw(&card_id(&row.project, &row.job));
            inbox.withdraw(&pull_card_id(&row.project, &row.job));
        }
        for row in &dropped {
            self.checks.drop_leftover(row, &before);
        }
    }
}

impl ChecksOps {
    fn fold_allowed(&self) {
        let approvals = self.sets.approvals_ref();
        let settings = self.gate.settings.as_ref();
        if let Some(approvals) = approvals {
            let all = approvals.all();
            for row in &all {
                let Some(project) = project_of_worktree(&row.project) else {
                    continue;
                };
                if row.from.is_none() && approvals.get(&project, &row.set).is_none() {
                    let mut moved = row.clone();
                    moved.project = project;
                    if approvals.put(moved).is_err() {
                        continue;
                    }
                }
                let _ = approvals.remove(&row.project, &row.set);
            }
        }
        if let Some(settings) = settings {
            for (folder, gate) in settings.all() {
                let Some(project) = project_of_worktree(&folder) else {
                    continue;
                };
                let has_one = settings.all().contains_key(&project);
                if gate.from.is_none() && !has_one && settings.put(&project, gate).is_err() {
                    continue;
                }
                let _ = settings.remove_where(|held, _| held == folder);
            }
        }
        if let Some(pending) = &self.gate.pending {
            for folder in pending.keys() {
                if project_of_worktree(&folder).is_some() {
                    let _ = pending.remove(&folder);
                }
            }
        }
    }

    pub(crate) fn drop_leftover(&self, row: &Row, rows: &[Row]) {
        let ended_empty = match row.state {
            JobState::Unfilled => true,
            JobState::Failed => row.unread.is_none(),
            _ => false,
        };
        let trees = self
            .mistakes
            .launcher
            .as_ref()
            .and_then(|l| l.worktrees.get().cloned());
        let (true, Some(builder), Some(trees), Some(data)) =
            (ended_empty, &row.builder, trees, &self.upgrades.data_dir)
        else {
            return;
        };
        let folder = PathBuf::from(&builder.folder);
        let ours = folder.starts_with(data.join(WORKTREES));
        let clone = main_root(&folder).or_else(|| main_root(Path::new(&row.project)));
        let (true, Some(clone)) = (ours, clone) else {
            return;
        };
        let shared = self.upgrades.build_root.get().cloned();
        let shared = shared.unwrap_or_else(build_target::shared_root);
        let build = crate::checks_sets::job_build(&shared, &folder, Some(&builder.folder));
        clear_attempt(trees.as_ref(), &clone, builder, rows, &row.project);
        if let Some(build) = build.filter(|_| !folder.exists()) {
            let _ = std::fs::remove_dir_all(build);
        }
    }
}
