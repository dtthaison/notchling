use crate::checks_gate::GATE_SET;
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use notchling_work::checks::approvals::Approval;
use notchling_work::checks::gate::ProjectGate;
use notchling_work::checks::repo::repo_dir;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const NIGHTLY: &str = "nightly";

pub fn gone(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute()
        && matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn source<'a>(
    rows: &'a [Approval],
    same_repo: &HashMap<String, bool>,
    set: &str,
    hash: &str,
) -> Option<&'a Approval> {
    rows.iter()
        .filter(|a| a.set == set && a.hash == hash)
        .filter(|a| same_repo.get(&a.project) == Some(&true))
        .max_by_key(|a| a.at.clone())
}

pub(crate) struct Reuse {
    pub set: String,
    pub hash: String,
    pub from: Approval,
}

impl ChecksOps {
    pub(crate) fn reusable(&self, root: &Path) -> Vec<Reuse> {
        let Some(approvals) = self.sets.approvals_ref() else {
            return Vec::new();
        };
        let root = &project_root(root);
        let project = root.display().to_string();
        let all = approvals.all();
        let sources: Vec<Approval> = all
            .iter()
            .filter(|a| a.project != project && a.set != NIGHTLY && a.from.is_none())
            .cloned()
            .collect();
        if sources.is_empty() {
            return Vec::new();
        }
        let home = self.sets.home.as_deref();
        let Some(repo) = repo_dir(root, home) else {
            return Vec::new();
        };
        let mut same_repo: HashMap<String, bool> = HashMap::new();
        for a in &sources {
            same_repo.entry(a.project.clone()).or_insert_with(|| {
                let place = PathBuf::from(&a.project);
                place.is_absolute()
                    && place.is_dir()
                    && repo_dir(&place, home).is_some_and(|r| r == repo)
            });
        }
        if !same_repo.values().any(|same| *same) {
            return Vec::new();
        }
        let (loaded, _) = self.nightly.configuration(root);
        let mut out = Vec::new();
        for (set, hash) in loaded.sets.iter().filter_map(|entry| entry.as_ref().ok()) {
            if set.name == NIGHTLY {
                continue;
            }
            let own = all
                .iter()
                .any(|a| a.project == project && a.set == set.name && a.hash == *hash);
            if own {
                continue;
            }
            if let Some(from) = source(&sources, &same_repo, &set.name, hash) {
                out.push(Reuse {
                    set: set.name.clone(),
                    hash: hash.clone(),
                    from: from.clone(),
                });
            }
        }
        out
    }

    pub(crate) fn inherit(&self, root: &Path) -> Vec<String> {
        let root = &project_root(root);
        let plan = self.reusable(root);
        let Some(approvals) = self.sets.approvals_ref().filter(|_| !plan.is_empty()) else {
            return Vec::new();
        };
        let project = root.display().to_string();
        let mut adopted = Vec::new();
        let mut gate_from = None;
        for reuse in plan {
            let approval = Approval {
                project: project.clone(),
                set: reuse.set.clone(),
                hash: reuse.hash,
                by: reuse.from.by.clone(),
                at: self.now_iso(),
                from: Some(reuse.from.project.clone()),
            };
            if approvals.put(approval).is_err() {
                continue;
            }
            if reuse.set == GATE_SET {
                gate_from = Some(reuse.from.project);
            }
            adopted.push(reuse.set);
        }
        if let (Some(from), Some(settings)) = (gate_from, self.gate.settings.as_ref()) {
            let _held = self.hook_held();
            let theirs = settings.get(&from);
            let mine = settings.get(&project);
            if theirs.on && !mine.on && !mine.turned_off {
                let copy = ProjectGate {
                    turned_off: false,
                    from: Some(from),
                    ..theirs
                };
                let _ = settings.put(&project, copy);
            }
        }
        adopted
    }

    pub(crate) fn forget_copies(&self, gone: impl Fn(&str) -> bool) {
        if let Some(approvals) = self.sets.approvals_ref() {
            let _ = approvals.remove_where(|a| a.from.is_some() && gone(&a.project));
        }
        if let Some(settings) = self.gate.settings.as_ref() {
            let _ = settings.remove_where(|project, g| g.from.is_some() && gone(project));
        }
    }
}

#[cfg(test)]
#[path = "inherit_tests.rs"]
mod checks_inherit_tests;
