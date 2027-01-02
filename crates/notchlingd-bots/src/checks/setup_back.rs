use super::features::project_lock;
use super::offers::MAX_CONFIG_BYTES;
use super::setup::check_hook_reply;
use super::setup_queue::QueuedJob;
use super::setup_undo::Chosen;
use crate::checks_fold::leftover_of;
use crate::checks_mistakes_build::git_words;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::card_id;
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::approvals::Approval;
use notchling_work::checks::config::{sha256_hex, CONFIG_PATH};
use notchling_work::checks::files::{probe_under, Probe};
use notchling_work::checks::repo::main_root;
use notchling_work::checks::undo::{
    self, Aside, GateWrote, JobNow, Left, Now, Part, PlaceNow, Plan, Reason, Record, Stay,
};
use notchling_work::checks::upgrades::{JobState, Kept, Row};
use notchling_work::checks::write_under::{self, RemoveFail, WriteFail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

const STOP_WITHIN: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct Taken {
    pub(crate) went: Vec<Part>,
    pub(crate) stays: Vec<Stay>,
    pub(crate) failed: Vec<(Part, String)>,
}

impl Taken {
    fn add(&mut self, part: &Part, done: Result<(), String>) {
        match done {
            Ok(()) => self.went.push(part.clone()),
            Err(why) => self.failed.push((part.clone(), why)),
        }
    }

    fn unread(&mut self, why: &str) {
        let ran =
            |part: &Part| matches!(part, Part::Job { state, .. } if *state == JobNow::Running);
        let (ran, went) = std::mem::take(&mut self.went).into_iter().partition(ran);
        self.went = went;
        let named = |part: Part| (part, why.to_string());
        self.failed.extend(Vec::into_iter(ran).map(named));
    }
}

fn file_now(root: &Path) -> Option<String> {
    match probe_under(root, CONFIG_PATH, MAX_CONFIG_BYTES as usize) {
        Probe::File(bytes) => Some(sha256_hex(&bytes)),
        Probe::Missing => None,
        _ => Some(String::new()),
    }
}

fn asides_now(root: &Path) -> Vec<Aside> {
    let Some((folder, name)) = CONFIG_PATH.split_once('/') else {
        return Vec::new();
    };
    let read = |file: String| {
        let path = format!("{folder}/{file}");
        match probe_under(root, &path, MAX_CONFIG_BYTES as usize) {
            Probe::File(bytes) => Some(Aside {
                path,
                sha256: sha256_hex(&bytes),
            }),
            _ => None,
        }
    };
    let found = write_under::asides_under(root, folder, name);
    found.into_iter().filter_map(read).collect()
}

fn tracked(root: &Path) -> Option<bool> {
    if main_root(root).is_none() {
        return Some(false);
    }
    let listed = git_words(root, &["ls-files", "-z", "--", CONFIG_PATH]);
    listed.ok().map(|out| !out.is_empty())
}

fn moved() -> String {
    t::settings::checks_undo_moved().to_string()
}

fn of_setup(record: &Record, row: &Row) -> bool {
    row.setup.as_deref() == Some(record.setup.as_str())
}

fn runs(record: &Record, row: &Row) -> bool {
    row.state == JobState::Running && of_setup(record, row)
}

impl ChecksOps {
    pub(crate) fn pending_sets(&self, project: &str) -> Option<BTreeMap<String, String>> {
        let store = self.gate.pending.as_ref()?;
        store.get(project).map(|pending| pending.sets)
    }

    fn undo_queue(&self, record: &Record) -> Result<Vec<QueuedJob>, ApiError> {
        let Some(queue) = &self.upgrades.setup_queue else {
            return Ok(Vec::new());
        };
        let all = queue.waiting(None).map_err(ApiError::internal)?;
        let ours = |q: &QueuedJob| q.consent_id == record.setup;
        Ok(all.into_iter().filter(ours).collect())
    }

    fn undo_rows(&self) -> Result<Vec<Row>, ApiError> {
        match &self.upgrades.jobs {
            Some(store) => store.read(None).map_err(ApiError::internal),
            None => Ok(Vec::new()),
        }
    }

    fn undo_places(&self, record: &Record, rows: &[Row], queue: &[QueuedJob]) -> Vec<PlaceNow> {
        let mut all: BTreeSet<Left> = record.places.iter().cloned().collect();
        let mut add = |job: &str, place: Kept| {
            all.insert(Left {
                job: job.to_string(),
                branch: place.branch,
                folder: place.folder,
            })
        };
        for row in rows.iter().filter(|row| of_setup(record, row)) {
            for place in row.place().into_iter().chain(row.also.iter().cloned()) {
                add(&row.job, place);
            }
        }
        for row in queue {
            let data = self.upgrades.data_dir.as_deref();
            let left = data.and_then(|data| leftover_of(data, row));
            for place in left.into_iter().chain(row.kept.iter().cloned()) {
                add(&row.job, place);
            }
        }
        let look = |left: Left| {
            let place = Kept {
                branch: left.branch.clone(),
                folder: left.folder.clone(),
            };
            let on_it = || rows.iter().filter(|r| r.place().as_ref() == Some(&place));
            let running = on_it().any(|r| r.state == JobState::Running);
            if running || !self.is_there(&record.project, &place) {
                return None;
            }
            let held = on_it().any(|r| r.busy() || r.ready());
            let empty = || self.empty(&record.project, &place, rows, &[]).is_some();
            Some(PlaceNow {
                pull: on_it().find_map(|r| self.pull_of(rows, r)),
                work: held || !empty(),
                job: left.job,
                branch: left.branch,
                folder: left.folder,
            })
        };
        all.into_iter().filter_map(look).collect()
    }

    pub(crate) fn undo_now(&self, record: &Record) -> Result<Now, ApiError> {
        let root = Path::new(&record.project);
        let rows = self.undo_rows()?;
        let queue = self.undo_queue(record)?;
        let running: Vec<&Row> = rows.iter().filter(|row| runs(record, row)).collect();
        let runs_too = |q: &&QueuedJob| running.iter().any(|r| r.job == q.job);
        let in_queue = queue.iter().filter(|q| !runs_too(q));
        let jobs = in_queue
            .map(|q| (q.job.clone(), JobNow::Waiting))
            .chain(running.iter().map(|r| (r.job.clone(), JobNow::Running)))
            .collect();
        let approvals = self.sets.approvals_ref().map(|all| all.all());
        let of_project = approvals.unwrap_or_default().into_iter();
        let wrote = record.file.as_ref();
        let file = wrote.and_then(|_| file_now(root));
        let asides = wrote.map(|_| asides_now(root)).unwrap_or_default();
        let any = file.is_some() || !asides.is_empty();
        Ok(Now {
            tracked: any.then(|| tracked(root)).flatten(),
            file,
            asides,
            approvals: of_project.filter(|a| a.project == record.project).collect(),
            gate: self.gate_settings_of(&record.project)?,
            pending: self.pending_sets(&record.project),
            hook: self.gate_mark(),
            hook_needed: self.hook_needed_but_for(&record.project)?,
            jobs,
            places: self.undo_places(record, &rows, &queue),
        })
    }

    fn take_job(&self, record: &Record, job: &str) -> Result<(), String> {
        let (Some(store), Some(queue)) = (&self.upgrades.jobs, &self.upgrades.setup_queue) else {
            return Err(t::settings::checks_upgrades_no_data().to_string());
        };
        let late = || t::settings::checks_undo_still_running().to_string();
        let of_job = |q: &QueuedJob| q.consent_id == record.setup && q.job == job;
        for waited in queue.waiting(None)?.into_iter().filter(of_job) {
            queue.take(&waited.project, job)?;
            if self.under_way(&waited.project, job) {
                return Err(late());
            }
        }
        let rows = store.read(None)?;
        for row in rows.iter().filter(|r| r.job == job && runs(record, r)) {
            let stops = &self.upgrades.undo.stops;
            let ended = stops.stop(&card_id(&row.project, job), STOP_WITHIN);
            let after = store.get(&row.project, job);
            if !ended || after.is_some_and(|row| runs(record, &row)) {
                return Err(late());
            }
        }
        Ok(())
    }

    fn drop_place(&self, record: &Record, branch: &str, folder: &str) -> Result<(), String> {
        let place = Kept {
            branch: branch.to_string(),
            folder: folder.to_string(),
        };
        let rows = self.undo_rows().map_err(|e| e.message)?;
        let gone = self.drop_empty(&record.project, &place, &rows, &[]);
        match gone || !self.is_there(&record.project, &place) {
            true => Ok(()),
            false => Err(moved()),
        }
    }

    fn take_gate(&self, record: &Record, now: &Now) -> Result<(), String> {
        let _held = self.hook_held();
        let waited = record.pending.is_some() && record.pending == now.pending;
        if let Some(store) = self.gate.pending.as_ref().filter(|_| waited) {
            if self.pending_sets(&record.project) != record.pending {
                return Err(moved());
            }
            store.remove(&record.project)?;
        }
        let Some(wrote) = &record.gate else {
            return Ok(());
        };
        let settings = self.gate.settings().map_err(|e| e.message)?;
        let back = undo::gate_back(wrote, &now.gate);
        match settings.restore_if(&record.project, &now.gate, back)? {
            true => Ok(()),
            false => Err(moved()),
        }
    }

    fn hook_needed_but_for(&self, project: &str) -> Result<bool, ApiError> {
        let gates = self.gate.settings()?.all();
        let waiting = self.gate.pending.as_ref().map(|all| all.keys());
        let on = gates.iter().filter(|(_, gate)| gate.on);
        let mut all = on.map(|(other, _)| other).chain(waiting.iter().flatten());
        Ok(all.any(|other| other != project))
    }

    fn pass_hook(&self, record: &Record) -> Result<(), String> {
        let Some(records) = &self.upgrades.undo.records else {
            return Ok(());
        };
        let gates = self.gate.settings().map_err(|e| e.message)?.all();
        records.pass_hook(&record.setup, |other| {
            let on = gates.get(&other.project).is_some_and(|gate| gate.on);
            let turned_on = |wrote: &GateWrote| wrote.after.on && !wrote.before.on;
            let waits = other.pending.is_some();
            (on && other.gate.as_ref().is_some_and(turned_on))
                || (waits && other.pending == self.pending_sets(&other.project))
        })
    }

    fn keep_hook(&self, record: &Record) -> Result<(), String> {
        let _held = self.hook_held();
        let needed = self.hook_needed_but_for(&record.project);
        match needed.map_err(|e| e.message)? {
            true => self.pass_hook(record),
            false => Err(moved()),
        }
    }

    fn take_hook(&self, record: &Record, now: &Now) -> Result<bool, String> {
        let _held = self.hook_held();
        let of_api = |e: ApiError| e.message;
        let edited = self.gate_mark().is_some_and(|m| now.hook != Some(m));
        let wrote = record.gate.as_ref();
        let left = wrote.map_or(now.gate.on, |wrote| undo::gate_back(wrote, &now.gate).on);
        let gate = self.gate_settings_of(&record.project).map_err(of_api)?;
        if edited || (gate.on && !left) {
            return Err(moved());
        }
        if self.hook_needed_but_for(&record.project).map_err(of_api)? {
            return self.pass_hook(record).map(|()| false);
        }
        let remove = self.upgrades.undo.remove_hook.get();
        let remove = remove.ok_or_else(|| t::settings::checks_undo_no_installer().to_string())?;
        remove().and_then(check_hook_reply).map_err(of_api)?;
        match self.gate_mark() {
            None => Ok(true),
            Some(_) => Err(moved()),
        }
    }

    fn take_approval(
        &self,
        record: &Record,
        now: &Now,
        set: &str,
        hash: &str,
    ) -> Result<(), String> {
        let Some(approvals) = self.sets.approvals_ref() else {
            return Err(t::settings::checks_upgrades_no_data().to_string());
        };
        let same = |a: &Approval| a.project == record.project && a.set == set && a.hash == hash;
        approvals.remove_where(|a| same(a) && now.approvals.contains(a))?;
        match approvals.all().iter().any(same) {
            true => Err(moved()),
            false => Ok(()),
        }
    }

    fn take_aside(&self, record: &Record, path: &str, sha256: &str) -> Result<(), String> {
        let root = Path::new(&record.project);
        let lock = project_lock(root);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let same = |aside: &Aside| aside.path == path && aside.sha256 == sha256;
        if !asides_now(root).iter().any(same) {
            return Err(moved());
        }
        let parts = path.split_once('/').zip(CONFIG_PATH.split_once('/'));
        let ((folder, aside), (_, name)) = parts.ok_or_else(moved)?;
        write_under::put_back_under(root, folder, aside, name).map_err(|fail| match fail {
            WriteFail::Exists => moved(),
            fail => fail.reason().to_string(),
        })
    }

    fn take_file(&self, record: &Record) -> Result<(), String> {
        let root = Path::new(&record.project);
        let lock = project_lock(root);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let ours = record
            .file
            .as_ref()
            .filter(|_| tracked(root) == Some(false));
        let ours = ours.filter(|ours| file_now(root).as_ref() == Some(&ours.sha256));
        let (ours, (folder, name)) = ours.zip(CONFIG_PATH.split_once('/')).ok_or_else(moved)?;
        let same = |bytes: &[u8]| sha256_hex(bytes) == ours.sha256;
        write_under::remove_under(root, folder, name, ours.new_folder, &same).map_err(|fail| {
            match fail {
                RemoveFail::Changed => moved(),
                RemoveFail::Aside(file) => {
                    t::settings::checks_undo_kept_aside(&format!("{folder}/{file}"))
                }
                RemoveFail::Write(fail) => fail.reason().to_string(),
            }
        })
    }

    pub(crate) fn take_back(&self, chosen: &Chosen) -> Taken {
        let (record, now) = (&chosen.record, &chosen.now);
        let mut taken = Taken {
            stays: chosen.plan.stays.clone(),
            ..Taken::default()
        };
        let left = |place: &PlaceNow| Left {
            job: place.job.clone(),
            branch: place.branch.clone(),
            folder: place.folder.clone(),
        };
        let places: Vec<Left> = now.places.iter().map(left).collect();
        let known = places.clone();
        self.noted(&record.setup).note(|r| r.places = known);
        let mut back = Plan::default();
        for part in &chosen.plan.back {
            match part {
                Part::Job { job, .. } => taken.add(part, self.take_job(record, job)),
                _ => back.back.push(part.clone()),
            }
        }
        match self.undo_rows() {
            Ok(rows) => {
                let ended = self.undo_places(record, &rows, &[]);
                for place in ended.iter().filter(|place| !places.contains(&left(place))) {
                    back.place(place);
                }
            }
            Err(why) => taken.unread(&why.message),
        }
        taken.stays.append(&mut back.stays);
        let gate = back.back.iter().any(|p| matches!(p, Part::Gate { .. }));
        let gate = match gate {
            true => self.take_gate(record, now),
            false => Ok(()),
        };
        for part in &back.back {
            let done = match part {
                Part::Job { .. } => continue,
                Part::Branch { branch, folder, .. } => self.drop_place(record, branch, folder),
                Part::Gate { .. } => gate.clone(),
                Part::Hook => match gate.clone().and_then(|()| self.take_hook(record, now)) {
                    Ok(false) => {
                        taken.stays.push(Stay {
                            what: Part::Hook,
                            reason: Reason::Needed,
                            pull: None,
                        });
                        continue;
                    }
                    done => done.map(drop),
                },
                Part::Approval { set, hash } => self.take_approval(record, now, set, hash),
                Part::Aside { path, sha256 } => self.take_aside(record, path, sha256),
                Part::File { .. } => self.take_file(record),
            };
            taken.add(part, done);
        }
        let stays = &chosen.plan.stays;
        if stays.iter().any(|stay| stay.reason == Reason::Needed) {
            if let Err(why) = self.keep_hook(record) {
                taken.stays.retain(|stay| stay.what != Part::Hook);
                taken.failed.push((Part::Hook, why));
            }
        }
        taken
    }
}
