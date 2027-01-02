use crate::checks_asks::offers::offer_key;
use crate::checks_asks::setup_queue::QueuedJob;
use crate::checks_asks::ChecksAsks;
use crate::checks_inherit::gone;
use crate::checks_mistakes_build::{folder_for, Worktrees, WORKTREES};
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use crate::checks_upgrades::pull::pull_card_id;
use crate::checks_upgrades::{card_id, project_key, CARD_PREFIX};
use crate::inbox_ops::InboxOps;
use notchling_engine::delegate::build_target;
use notchling_engine::inbox::{Item, State, CHECKS_PULL_ID_PREFIX};
use notchling_work::checks::pids::Pids;
use notchling_work::checks::repo::main_root;
use notchling_work::checks::setup_branch::stood_on;
use notchling_work::checks::upgrades::{Jobs, Kept, Row};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Homes = BTreeMap<String, String>;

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

fn is_own_checkout(data: &Path, folder: &Path) -> bool {
    let real = std::fs::canonicalize(folder).ok().or_else(|| {
        let parent = std::fs::canonicalize(folder.parent()?).ok()?;
        Some(parent.join(folder.file_name()?))
    });
    let ours = std::fs::canonicalize(data.join(WORKTREES)).ok();
    ours.is_some() && real.as_deref().and_then(Path::parent) == ours.as_deref()
}

fn clone_of(project: &str) -> Option<PathBuf> {
    (!gone(project))
        .then(|| main_root(Path::new(project)))
        .flatten()
}

fn is_open(inbox: &InboxOps, id: &str) -> bool {
    let card = inbox.own_item(id);
    card.is_some_and(|card| card.state == State::Open)
}

fn withdraw_dead(inbox: &InboxOps, cards: &[Item], rows: &[Row]) {
    let ids = |row: &Row| {
        [
            card_id(&row.project, &row.job),
            pull_card_id(&row.project, &row.job),
        ]
    };
    let known: BTreeSet<String> = rows.iter().flat_map(ids).collect();
    let asks = |id: &str| {
        let mut kinds = [CARD_PREFIX, CHECKS_PULL_ID_PREFIX].into_iter();
        kinds.any(|kind| id.strip_prefix(kind).is_some_and(|key| !key.contains(':')))
    };
    for card in cards.iter().filter(|card| card.state == State::Open) {
        if asks(&card.id) && !known.contains(&card.id) {
            inbox.withdraw(&card.id);
        }
    }
}

impl ChecksAsks {
    pub(crate) fn fold_worktrees(&self, inbox: &InboxOps, open: &[PathBuf]) {
        self.fold_offers(inbox);
        self.checks.fold_allowed();
        self.fold_upgrades(inbox, open);
    }

    fn fold_offers(&self, inbox: &InboxOps) {
        let home = |folder: &str| Some(offer_key(Path::new(folder))).filter(|key| key != folder);
        let book = self.checks.offers.book();
        let offered: Vec<(String, String)> = book
            .offered
            .iter()
            .filter(|(folder, _)| home(folder).is_some())
            .map(|(folder, mark)| (folder.clone(), mark.item.clone()))
            .collect();
        let declined: Vec<(String, String)> = book
            .declined
            .keys()
            .filter_map(|folder| Some((folder.clone(), home(folder)?)))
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

    fn fold_upgrades(&self, inbox: &InboxOps, open: &[PathBuf]) {
        let Some(jobs) = self.checks.upgrades.jobs.clone() else {
            return;
        };
        let cards = inbox.own_items();
        let Ok(rows) = jobs.read(None) else {
            return;
        };
        withdraw_dead(inbox, &cards, &rows);
        let mut homes: Homes = rows
            .iter()
            .filter_map(|row| Some((row.project.clone(), home_of(row)?)))
            .collect();
        for row in &rows {
            let at_home = homes.get(&row.project);
            let held = |project: &String| self.checks.under_way(project, &row.job);
            if at_home.is_some_and(|home| held(home) || held(&row.project)) {
                homes.remove(&row.project);
            }
        }
        self.checks.fold_waiting(&rows, &homes, open);
        if !homes.is_empty() {
            self.fold_jobs(inbox, &jobs, &rows, &homes, open);
        }
    }

    fn fold_jobs(
        &self,
        inbox: &InboxOps,
        jobs: &Jobs,
        rows: &[Row],
        homes: &Homes,
        open: &[PathBuf],
    ) {
        for row in rows {
            if homes.contains_key(&row.project) && !row.stays_put(rows) {
                self.checks.drop_leftover(row, rows, open);
            }
        }
        let met: BTreeSet<&String> = homes.iter().flat_map(|(was, home)| [was, home]).collect();
        let left: BTreeMap<Kept, bool> = rows
            .iter()
            .filter(|row| met.contains(&row.project))
            .filter_map(|row| {
                let place = row.place()?;
                let home = homes.get(&row.project).unwrap_or(&row.project);
                let there = self.checks.is_there(home, &place);
                Some((place, there))
            })
            .collect();
        let home = |row: &Row| homes.get(&row.project).cloned();
        let there = |place: &Kept| left.get(place).copied().unwrap_or(true);
        let Ok(folded) = jobs.fold(&home, &there) else {
            return;
        };
        let mut asked = BTreeSet::new();
        for row in &folded.settled {
            let pull = pull_card_id(&row.project, &row.job);
            if is_open(inbox, &pull) {
                asked.extend(homes.get(&row.project).map(|home| (home, &row.job)));
            }
            inbox.withdraw(&card_id(&row.project, &row.job));
            inbox.withdraw(&pull);
        }
        for row in &folded.replaced {
            inbox.withdraw(&card_id(&row.project, &row.job));
        }
        for (home, job) in asked {
            if !is_open(inbox, &pull_card_id(home, job)) {
                let args = json!({"path": home, "job": job});
                let _ = self.checks.upgrades_pull(&args);
            }
        }
    }
}

pub(crate) fn leftover_of(data: &Path, row: &QueuedJob) -> Option<Kept> {
    let branch = row.leftover.clone()?;
    let name = format!("{}-{branch}", project_key(&row.project));
    let folder = folder_for(data, &name).display().to_string();
    Some(Kept { branch, folder })
}

pub(crate) struct Empty {
    trees: Arc<dyn Worktrees>,
    clone: PathBuf,
    build: Option<PathBuf>,
}

impl ChecksOps {
    pub fn link_programs(&self, programs: Pids) {
        let _ = self.upgrades.programs.set(programs);
    }

    pub fn programs(&self) -> Option<&Pids> {
        self.upgrades.programs.get()
    }

    pub(crate) fn fold_allowed(&self) {
        if let Some(approvals) = self.sets.approvals_ref() {
            let _ = approvals.fold(&project_of_worktree);
        }
        if let Some(settings) = self.gate.settings.as_ref() {
            let project = |folder: String| Some((project_of_worktree(&folder)?, folder));
            let folders = settings.all().into_keys();
            let moving: Vec<(String, String)> = folders.filter_map(project).collect();
            let _held = (!moving.is_empty()).then(|| self.hook_held());
            for (project, folder) in moving {
                let all = settings.all();
                let Some(gate) = all.get(&folder).cloned() else {
                    continue;
                };
                let has_one = all.contains_key(&project);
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

    fn fold_waiting(&self, rows: &[Row], homes: &Homes, open: &[PathBuf]) {
        let (Some(queue), Some(data)) = (&self.upgrades.setup_queue, &self.upgrades.data_dir)
        else {
            return;
        };
        let waiting = queue.waiting(None).unwrap_or_default();
        let works = |project: &str| rows.iter().any(|r| r.project == project && r.busy());
        let held: BTreeSet<&String> = waiting
            .iter()
            .filter(|row| self.under_way(&row.project, &row.job))
            .map(|row| &row.project)
            .collect();
        let moving: Homes = waiting
            .iter()
            .filter(|row| !works(&row.project) && !held.contains(&row.project))
            .map(|row| row.project.clone())
            .filter_map(|project| {
                let home = homes.get(&project).cloned();
                let home = home.or_else(|| project_of_worktree(&project))?;
                Some((project, home))
            })
            .collect();
        if moving.is_empty() {
            return;
        }
        let place = |row: &QueuedJob| leftover_of(data, row);
        let mut left: Vec<Kept> = Vec::new();
        for row in &waiting {
            if let Some((home, place)) = moving.get(&row.project).zip(place(row)) {
                self.drop_empty(home, &place, rows, open);
                left.extend(Some(place).filter(|place| self.is_there(home, place)));
            }
        }
        let home = |row: &QueuedJob| moving.get(&row.project).cloned();
        let kept = |row: &QueuedJob| place(row).filter(|place| left.contains(place));
        for project in queue.fold(&home, &kept).unwrap_or_default() {
            self.pump_later(project);
        }
    }

    pub(crate) fn pump_later(&self, project: String) {
        let Some(ops) = self.me.upgrade() else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("checks-setup-queue".to_string())
            .spawn(move || ops.pump_setup_queue(&project));
    }

    fn checkouts(&self) -> Option<Arc<dyn Worktrees>> {
        self.mistakes.launcher.as_ref()?.worktrees.get().cloned()
    }

    pub(crate) fn is_there(&self, project: &str, place: &Kept) -> bool {
        let asked = self.checkouts().zip(clone_of(project));
        Path::new(&place.folder).exists()
            || asked.is_none_or(|(trees, clone)| !trees.branch_gone(&clone, &place.branch))
    }

    fn in_use(&self, folder: &Path, open: &[PathBuf]) -> bool {
        let Ok(folder) = std::fs::canonicalize(folder) else {
            return false;
        };
        let inside = |at: &PathBuf| {
            let at = std::fs::canonicalize(at).unwrap_or_else(|_| at.clone());
            at.starts_with(&folder)
        };
        let programs = self.programs();
        open.iter().any(inside) || programs.is_none_or(|all| all.in_folder(&folder))
    }

    pub(crate) fn drop_leftover(&self, row: &Row, rows: &[Row], open: &[PathBuf]) {
        if let Some(place) = row.place().filter(|_| !row.busy() && !row.ready()) {
            self.drop_empty(&row.project, &place, rows, open);
        }
    }

    pub(crate) fn drop_empty(
        &self,
        project: &str,
        place: &Kept,
        rows: &[Row],
        open: &[PathBuf],
    ) -> bool {
        let Some(empty) = self.empty(project, place, rows, open) else {
            return false;
        };
        if let Some(build) = empty.build {
            let _ = std::fs::remove_dir_all(build);
        }
        let folder = Path::new(&place.folder);
        let gone = empty.trees.remove(&empty.clone, &place.branch, folder);
        gone.is_ok()
    }

    pub(crate) fn empty(
        &self,
        project: &str,
        place: &Kept,
        rows: &[Row],
        open: &[PathBuf],
    ) -> Option<Empty> {
        let (trees, data) = (self.checkouts()?, self.upgrades.data_dir.as_ref()?);
        let folder = PathBuf::from(&place.folder);
        let clone = main_root(&folder).or_else(|| clone_of(project));
        let clone = clone.filter(|_| is_own_checkout(data, &folder))?;
        let shared = self.upgrades.build_root.get().cloned();
        let shared = shared.unwrap_or_else(build_target::shared_root);
        let build = crate::checks_sets::job_build(&shared, &folder, Some(&place.folder));
        let home = project_of_worktree(project);
        let built_on = |project: &str| stood_on(rows, project, &place.branch);
        let held = built_on(project)
            || home.as_deref().is_some_and(built_on)
            || trees.holds_work(&clone, &place.branch, &folder)
            || self.in_use(&folder, open)
            || build
                .as_deref()
                .is_some_and(|build| self.in_use(build, &[]));
        (!held).then_some(Empty {
            trees,
            clone,
            build,
        })
    }
}
