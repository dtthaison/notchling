use crate::checks_gate::GATE_SET;
use crate::checks_ops::ChecksOps;
use notchling_engine::checks::approvals::Approval;
use notchling_engine::checks::repo::repo_dir;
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
        .max_by_key(|a| (a.from.is_none(), a.at.clone()))
}

impl ChecksOps {
    pub(crate) fn inherit(&self, root: &Path) -> Vec<String> {
        let Some(approvals) = self.sets.approvals_ref() else {
            return Vec::new();
        };
        let project = root.display().to_string();
        let all = approvals.all();
        let others: Vec<Approval> = all
            .iter()
            .filter(|a| a.project != project && a.set != NIGHTLY)
            .cloned()
            .collect();
        if others.is_empty() {
            return Vec::new();
        }
        let Some(repo) = repo_dir(root) else {
            return Vec::new();
        };
        let mut same_repo: HashMap<String, bool> = HashMap::new();
        for a in &others {
            same_repo.entry(a.project.clone()).or_insert_with(|| {
                let place = PathBuf::from(&a.project);
                place.is_absolute() && place.is_dir() && repo_dir(&place).is_some_and(|r| r == repo)
            });
        }
        if !same_repo.values().any(|same| *same) {
            return Vec::new();
        }
        let (loaded, _) = self.nightly.configuration(root);
        let mut adopted = Vec::new();
        let mut gate_from = None;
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
            let Some(from) = source(&others, &same_repo, &set.name, hash) else {
                continue;
            };
            let approval = Approval {
                project: project.clone(),
                set: set.name.clone(),
                hash: hash.clone(),
                by: from.by.clone(),
                at: self.now_iso(),
                from: Some(from.project.clone()),
            };
            if approvals.put(approval).is_err() {
                continue;
            }
            if set.name == GATE_SET {
                gate_from = Some(from.project.clone());
            }
            adopted.push(set.name.clone());
        }
        if let (Some(from), Some(settings)) = (gate_from, self.gate.settings.as_ref()) {
            let theirs = settings.get(&from);
            if theirs.on && !settings.get(&project).on {
                let _ = settings.put(&project, theirs);
            }
        }
        adopted
    }
}

#[cfg(test)]
#[path = "checks_inherit_tests.rs"]
mod checks_inherit_tests;
