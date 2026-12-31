use crate::checks_asks::offers::is_excluded_folder;
use crate::checks_mistakes_build::local_clone;
use crate::checks_ops::ChecksOps;
use notchling_engine::inbox::State as CardState;
use notchling_work::checks::ledger::{Ledger, Row, State};
use notchling_work::checks::repo::{is_repo_key, repo_of};
use std::path::{Path, PathBuf};

pub fn short_name(project: &str) -> &str {
    if is_repo_key(project) {
        return project;
    }
    Path::new(project)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(project)
}

fn in_job_folder(root: &Path) -> bool {
    let parts: Vec<&str> = root.iter().filter_map(|part| part.to_str()).collect();
    parts.iter().enumerate().any(|(at, part)| {
        *part == "jobs"
            && parts[at.saturating_sub(2)..at]
                .iter()
                .any(|above| above.starts_with(".claude"))
    })
}

pub(super) const MOUNTS: &str = "/Volumes";

#[cfg(unix)]
pub(super) fn device(at: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(at).ok().map(|meta| meta.dev())
}

#[cfg(not(unix))]
pub(super) fn device(_: &Path) -> Option<u64> {
    None
}

pub(super) fn mount_of(at: &Path, device: impl Fn(&Path) -> Option<u64>) -> Option<PathBuf> {
    let (found, on) = at
        .ancestors()
        .find_map(|part| Some((part, device(part)?)))?;
    found
        .ancestors()
        .take_while(|part| device(part) == Some(on))
        .last()
        .map(Path::to_path_buf)
}

pub(super) fn gone_for_good(clone: &Path, mounts: &Path) -> bool {
    let unmounted = clone.parent() == Some(mounts) && !clone.exists();
    !unmounted && clone.parent().is_some_and(Path::is_dir)
}

impl ChecksOps {
    fn buildable_clone(&self, at: &Path) -> Option<String> {
        let root = local_clone(at)?;
        let mut never = self.offers.temp_roots();
        never.extend(self.mistakes.data_dir.clone());
        (!is_excluded_folder(&root, None, &never) && !in_job_folder(&root))
            .then(|| root.display().to_string())
    }

    pub(super) fn buildable_root(&self, project: &str) -> Option<String> {
        if !is_repo_key(project) {
            return self.buildable_clone(Path::new(project));
        }
        let rows = self
            .mistakes
            .ledger
            .as_ref()
            .map(|ledger| ledger.rows(None))
            .unwrap_or_default();
        self.local_projects(None, &rows)
            .into_iter()
            .filter(|local| repo_of(Path::new(local)).as_deref() == Some(project))
            .find_map(|local| self.buildable_clone(Path::new(&local)))
    }

    pub(super) fn give_up(&self, row: &Row) {
        let inbox = self.gate.inbox.get();
        let open = inbox
            .zip(row.card.as_deref())
            .and_then(|(inbox, card)| inbox.own_item(card))
            .filter(|item| item.state == CardState::Open);
        if let (Some(inbox), Some(item)) = (inbox, open) {
            let folder = item.open.as_ref().and_then(|open| open["folder"].as_str());
            let clone = Path::new(folder.unwrap_or(&row.project));
            let was_on = item.open.as_ref().and_then(|open| open["mount"].as_str());
            let off_its_mount = was_on
                .is_some_and(|was| mount_of(clone, device).as_deref() != Some(Path::new(was)));
            if off_its_mount || !gone_for_good(clone, Path::new(MOUNTS)) {
                return;
            }
            inbox.withdraw(&item.id);
        }
        self.unpropose(row);
    }

    fn unpropose(&self, row: &Row) {
        let Some(ledger) = &self.mistakes.ledger else {
            return;
        };
        let _ = ledger.update(&row.project, &row.fingerprint, |row| {
            if row.state == State::Proposed {
                row.state = match row.declined_ms {
                    Some(_) => State::Declined,
                    None => State::Seen,
                };
                row.proposed_ms = None;
                row.card = None;
            }
            Ok(())
        });
    }

    pub(super) fn withdraw_unbuildable(&self, ledger: &Ledger) {
        for row in ledger.rows(None) {
            if row.state == State::Proposed && self.buildable_root(&row.project).is_none() {
                self.give_up(&row);
            }
        }
    }
}
