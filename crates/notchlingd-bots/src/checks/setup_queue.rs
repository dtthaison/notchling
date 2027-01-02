use crate::bots_first_asks::on_job;
use crate::checks_fold::project_of_worktree;
use crate::checks_lessons::off_error;
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{job_taken, upgrade_of, NoStart, Started};
use crate::inbox_ops::for_card;
use notchling_engine::consent::{
    AnswerOn, Consent, State as ConsentState, CHECKS_SETUP, KEEP_CLOSED_MS,
};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::model::Scorecard;
pub use notchling_work::checks::upgrades::Kept;
use notchling_work::checks::upgrades::{brief, fits, job, packages_for, Job, JobState, Jobs, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const FILE: &str = "checks/setup_queue.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueState {
    #[default]
    Pending,
    Started,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedJob {
    pub project: String,
    pub job: String,
    pub rev: u32,
    pub brief_hash: String,
    #[serde(default)]
    pub consent_id: String,
    pub queued_ms: i64,
    #[serde(default)]
    pub state: QueueState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leftover: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
    #[serde(default)]
    pub limit_tries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_for: Option<String>,
}

impl QueuedJob {
    pub(crate) fn asked_project(&self) -> &str {
        self.asked_for.as_deref().unwrap_or(&self.project)
    }

    fn move_to(&mut self, home: &str, left: Option<Kept>) {
        let asked = self.asked_project().to_string();
        self.asked_for = (asked != home).then_some(asked);
        self.project = home.to_string();
        self.leftover = None;
        self.kept.extend(left);
    }

    fn pending(
        project: &str,
        consent_id: &str,
        (job, rev, brief_hash): (String, u32, String),
        now_ms: i64,
    ) -> QueuedJob {
        QueuedJob {
            project: project.to_string(),
            job,
            rev,
            brief_hash,
            consent_id: consent_id.to_string(),
            queued_ms: now_ms,
            state: QueueState::Pending,
            branch: None,
            error: None,
            leftover: None,
            kept: Vec::new(),
            limit_tries: 0,
            tool: None,
            asked_for: None,
        }
    }

    fn put_off(&mut self, why: String) {
        let places: Vec<String> = self
            .kept
            .iter()
            .map(|k| t::settings::checks_upgrades_kept_place(&k.branch, &k.folder))
            .collect();
        self.error = Some(match places.is_empty() {
            true => why,
            false => t::settings::checks_upgrades_kept(&why, &places.join("; ")),
        });
    }
}

#[derive(Default)]
pub(crate) struct Back {
    pub why: Option<String>,
    pub leftover: Option<String>,
    pub kept: Option<Kept>,
    pub at_limit: bool,
}

#[derive(Default)]
struct Marks {
    claimed: BTreeSet<(String, String)>,
    by_hand: BTreeSet<(String, String)>,
}

pub struct SetupQueue {
    path: PathBuf,
    marks: Mutex<Marks>,
    resumes: AtomicUsize,
}

fn mark_of(project: &str, job_id: &str) -> (String, String) {
    (project.to_string(), job_id.to_string())
}

struct OnPanic<F: Fn()>(F);

impl<F: Fn()> Drop for OnPanic<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            (self.0)();
        }
    }
}

impl SetupQueue {
    pub fn new(data_dir: &Path) -> SetupQueue {
        SetupQueue {
            path: data_dir.join(FILE),
            marks: Mutex::default(),
            resumes: AtomicUsize::new(0),
        }
    }

    fn hold(&self) -> MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn by_hand(&self, project: &str, job_id: &str) -> bool {
        self.hold().by_hand.contains(&mark_of(project, job_id))
    }

    fn read(&self) -> Result<Vec<QueuedJob>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))
    }

    fn write(&self, rows: &[QueuedJob]) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for setup queue".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn queued_jobs(&self, project: &str) -> Result<BTreeSet<String>, String> {
        let _held = self.hold();
        Ok(self
            .read()?
            .into_iter()
            .filter(|r| r.project == project)
            .map(|r| r.job)
            .collect())
    }

    pub fn waiting(&self, project: Option<&str>) -> Result<Vec<QueuedJob>, String> {
        let _held = self.hold();
        Ok(self
            .read()?
            .into_iter()
            .filter(|r| project.is_none_or(|p| r.project == p))
            .collect())
    }

    pub fn enqueue(
        &self,
        project: &str,
        consent_id: &str,
        items: Vec<(String, u32, String)>,
        now_ms: i64,
    ) -> Result<Vec<String>, String> {
        let _held = self.hold();
        let mut rows = self.read()?;
        let mut added = Vec::new();
        for item in items {
            if rows.iter().any(|r| r.project == project && r.job == item.0) {
                continue;
            }
            added.push(item.0.clone());
            rows.push(QueuedJob::pending(project, consent_id, item, now_ms));
        }
        if !added.is_empty() {
            self.write(&rows)?;
        }
        Ok(added)
    }

    pub(crate) fn keep(&self, asked: QueuedJob) -> Result<QueuedJob, String> {
        let mut marks = self.hold();
        let mut rows = self.read()?;
        let same = |r: &&mut QueuedJob| r.project == asked.project && r.job == asked.job;
        let kept = match rows.iter_mut().find(same) {
            Some(row) => {
                row.tool = asked.tool.or(row.tool.take());
                row.leftover = asked.leftover.or(row.leftover.take());
                row.clone()
            }
            None => {
                rows.push(asked.clone());
                asked
            }
        };
        self.write(&rows)?;
        marks.by_hand.insert(mark_of(&kept.project, &kept.job));
        Ok(kept)
    }

    pub fn claim_next(&self, project: &str, acting: bool) -> Result<Option<QueuedJob>, String> {
        let mut marks = self.hold();
        let mut rows = self.read()?;
        if rows
            .iter()
            .any(|r| r.project == project && r.state == QueueState::Started)
        {
            return Ok(None);
        }
        let may_start = |r: &QueuedJob| acting || marks.by_hand.contains(&mark_of(project, &r.job));
        let Some(pos) = rows
            .iter()
            .position(|r| r.project == project && r.state == QueueState::Pending && may_start(r))
        else {
            return Ok(None);
        };
        rows[pos].state = QueueState::Started;
        let next = rows[pos].clone();
        self.write(&rows)?;
        marks.claimed.insert(mark_of(project, &next.job));
        Ok(Some(next))
    }

    pub fn set_branch(&self, project: &str, job_id: &str, branch: &str) -> Result<(), String> {
        let _held = self.hold();
        let mut rows = self.read()?;
        let Some(row) = rows
            .iter_mut()
            .find(|r| r.project == project && r.job == job_id && r.state == QueueState::Started)
        else {
            return Ok(());
        };
        row.branch = Some(branch.to_string());
        row.leftover = None;
        self.write(&rows)
    }

    fn give_up_claim(&self, project: &str, job_id: &str) {
        self.hold().claimed.remove(&mark_of(project, job_id));
    }

    pub fn reset_to_pending(&self, project: &str, job_id: &str) -> Result<(), String> {
        self.put_back(project, job_id, None, None)
    }

    pub fn put_back(
        &self,
        project: &str,
        job_id: &str,
        why: Option<String>,
        leftover: Option<String>,
    ) -> Result<(), String> {
        let back = Back {
            why,
            leftover,
            ..Back::default()
        };
        self.give_back(project, job_id, back)
    }

    pub(crate) fn give_back(&self, project: &str, job_id: &str, back: Back) -> Result<(), String> {
        let mut marks = self.hold();
        marks.claimed.remove(&mark_of(project, job_id));
        let mut rows = self.read()?;
        if let Some(pos) = rows
            .iter()
            .position(|r| r.project == project && r.job == job_id && r.state == QueueState::Started)
        {
            let row = &mut rows[pos];
            row.state = QueueState::Pending;
            row.branch = None;
            row.error = None;
            row.leftover = back.leftover.or(row.leftover.take());
            row.kept.extend(back.kept);
            row.limit_tries += u32::from(back.at_limit);
            if let Some(why) = back.why {
                row.put_off(why);
                rows[pos..].rotate_left(1);
            }
            self.write(&rows)?;
        }
        Ok(())
    }

    pub fn take(&self, project: &str, job_id: &str) -> Result<Option<QueuedJob>, String> {
        let mut marks = self.hold();
        marks.claimed.remove(&mark_of(project, job_id));
        let mut rows = self.read()?;
        let this = |r: &QueuedJob| r.project == project && r.job == job_id;
        let taken = rows.iter().find(|r| this(r)).cloned();
        if taken.is_some() {
            rows.retain(|r| !this(r));
            self.write(&rows)?;
        }
        marks.by_hand.remove(&mark_of(project, job_id));
        Ok(taken)
    }

    pub fn remove(&self, project: &str, job_id: &str) -> Result<(), String> {
        self.take(project, job_id).map(drop)
    }

    pub(crate) fn fold(
        &self,
        home_of: &dyn Fn(&QueuedJob) -> Option<String>,
        left: &dyn Fn(&QueuedJob) -> Option<Kept>,
    ) -> Result<BTreeSet<String>, String> {
        let mut marks = self.hold();
        let (mut staying, mut moving) = (Vec::new(), Vec::new());
        let rows = self.read()?;
        let at_work = |project: &str| {
            let started = |r: &QueuedJob| r.project == project && r.state == QueueState::Started;
            rows.iter().any(started)
        };
        for row in &rows {
            match home_of(row).filter(|_| !at_work(&row.project)) {
                Some(home) => moving.push((row.clone(), home)),
                None => staying.push(row.clone()),
            }
        }
        let mut homes = BTreeSet::new();
        let mut by_hand = Vec::new();
        for (mut row, home) in moving {
            by_hand.push((mark_of(&row.project, &row.job), mark_of(&home, &row.job)));
            let place = left(&row);
            row.move_to(&home, place);
            let same = |r: &&mut QueuedJob| r.project == home && r.job == row.job;
            match staying.iter_mut().find(same) {
                Some(held) => {
                    let new = row.kept.into_iter().filter(|k| !held.kept.contains(k));
                    let new: Vec<Kept> = new.collect();
                    held.kept.extend(new);
                }
                None => staying.push(row),
            }
            homes.insert(home);
        }
        if !homes.is_empty() {
            self.write(&staying)?;
        }
        for (was, now) in by_hand {
            if marks.by_hand.remove(&was) {
                marks.by_hand.insert(now);
            }
        }
        Ok(homes)
    }

    pub fn started_rows(&self) -> Result<Vec<QueuedJob>, String> {
        let marks = self.hold();
        Ok(self
            .read()?
            .into_iter()
            .filter(|r| r.state == QueueState::Started)
            .filter(|r| !marks.claimed.contains(&mark_of(&r.project, &r.job)))
            .collect())
    }

    pub fn pending_projects(&self) -> Result<Vec<String>, String> {
        let _held = self.hold();
        let mut projects = BTreeSet::new();
        for row in self.read()? {
            if row.state == QueueState::Pending {
                projects.insert(row.project);
            }
        }
        Ok(projects.into_iter().collect())
    }
}

pub(crate) struct QueueOutcome {
    pub job: String,
    pub state: &'static str,
    pub reason: Option<&'static str>,
    pub error: Option<String>,
}

fn refuse_waiting(store: &Jobs, project: &str, spec: Option<&'static Job>, error: &str, now: i64) {
    let Some(spec) = spec else {
        return;
    };
    if store
        .get(project, &spec.id)
        .is_some_and(|r| job_taken(&r, now))
    {
        return;
    }
    let _ = store.refuse(project, spec, error, now);
}

pub(crate) fn asked_hash(spec: &Job, root: &str, asked: &str, card: &Scorecard) -> String {
    let map = crate::checks_mistakes::map_of(root)
        .and_then(|map| Some(format!("{asked}{}", map.strip_prefix(root)?)));
    let text = brief(spec, asked, &packages_for(spec, card), map.as_deref());
    sha256_hex(text.as_bytes())
}

fn part_matches_row(part: &Value, row: &QueuedJob) -> bool {
    part["kind"] == "job"
        && part["job"].as_str() == Some(row.job.as_str())
        && part["rev"].as_u64() == Some(u64::from(row.rev))
        && part["hash"].as_str() == Some(row.brief_hash.as_str())
}

impl ChecksOps {
    pub(crate) fn acting_on(&self) -> bool {
        self.gate.link.get().is_some_and(|link| (link.acting)())
    }

    pub(crate) fn may_start(&self, project: &str, job_id: &str) -> bool {
        let queue = self.upgrades.setup_queue.as_ref();
        self.acting_on() || queue.is_some_and(|queue| queue.by_hand(project, job_id))
    }

    fn queued_consent(&self, row: &QueuedJob) -> Result<Option<Consent>, String> {
        self.upgrades
            .consent
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| "no consent store on this daemon".to_string())?
            .find_row(&row.consent_id)
            .map_err(|e| e.message)
    }

    fn verify_queued_consent(
        &self,
        row: &QueuedJob,
        consent: Option<Consent>,
    ) -> Result<(), String> {
        if row.consent_id.trim().is_empty() {
            return Err("that waiting job has no consent id".to_string());
        }
        let consent = consent.ok_or_else(|| {
            if (self.clock)() - row.queued_ms > KEEP_CLOSED_MS {
                t::settings::checks_upgrades_yes_old().to_string()
            } else {
                "that waiting job's consent card was not found".to_string()
            }
        })?;
        if consent.kind != CHECKS_SETUP || consent.change["action"] != "setup_parts" {
            return Err("that waiting job's consent card is for something else".to_string());
        }
        let used = match consent.state {
            ConsentState::Applying | ConsentState::Applied => true,
            ConsentState::Withdrawn => consent.used_op_id.is_some(),
            _ => false,
        };
        if !used {
            return Err("that waiting job's consent card was not allowed".to_string());
        }
        if consent.by.as_deref() != Some("mac") || consent.answer_on != AnswerOn::Mac {
            return Err("that waiting job's consent card was not allowed on this Mac".to_string());
        }
        let asked = row.asked_project();
        if consent.change["project"].as_str() != Some(asked)
            || consent.target != format!("{asked}#setup")
        {
            return Err("that waiting job's consent card is for another project".to_string());
        }
        let part_id = consent
            .parts
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|parts| parts.iter().find(|p| part_matches_row(p, row)))
            .and_then(|p| p["id"].as_str())
            .ok_or_else(|| t::settings::checks_upgrades_not_on_card().to_string())?;
        let allowed = consent
            .parts_allowed
            .as_ref()
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(part_id)));
        if !allowed {
            return Err("that waiting job was not ticked on the consent card".to_string());
        }
        let listed = consent.change["jobs"].as_array().is_some_and(|jobs| {
            jobs.iter().any(|j| {
                j["id"].as_str() == Some(part_id)
                    && j["job"].as_str() == Some(row.job.as_str())
                    && j["rev"].as_u64() == Some(u64::from(row.rev))
                    && j["hash"].as_str() == Some(row.brief_hash.as_str())
            })
        });
        if !listed {
            return Err("that waiting job does not match the consent card's job list".to_string());
        }
        Ok(())
    }

    fn recover_started_row(&self, queue: &SetupQueue, row: &QueuedJob) {
        let Some(store) = &self.upgrades.jobs else {
            return;
        };
        let Ok(rows) = store.read(Some(&row.project)) else {
            return;
        };
        let launched = rows
            .into_iter()
            .find(|existing| existing.job == row.job)
            .and_then(|existing| existing.builder)
            .is_some_and(|b| row.branch.as_deref() == Some(b.branch.as_str()));
        if !launched {
            let _ = queue.reset_to_pending(&row.project, &row.job);
        } else if let Ok(Some(waited)) = queue.take(&row.project, &row.job) {
            self.claim_for_setup(&waited);
            self.note_job_setup(&waited.project, &waited.job);
        }
    }

    fn drop_waiting(&self, queue: &SetupQueue, row: &QueuedJob, left: &mut BTreeSet<String>) {
        if job(&row.job).is_some() {
            self.claim_for_setup(row);
        }
        let _ = queue.remove(&row.project, &row.job);
        left.insert(row.consent_id.clone());
    }

    pub(crate) fn pump_setup_queue(&self, project: &str) -> Vec<QueueOutcome> {
        let mut outcomes = Vec::new();
        let Some(queue) = self.upgrades.setup_queue.clone() else {
            return outcomes;
        };
        let Some(store) = self.upgrades.jobs.clone() else {
            return outcomes;
        };
        let Some(launcher) = self.mistakes.launcher.clone() else {
            return outcomes;
        };
        let stopped = launcher.runner.get().is_none_or(|r| r.stopped());
        if stopped || launcher.worktrees.get().is_none() {
            return outcomes;
        }
        let mut left = BTreeSet::new();
        loop {
            let rows = store.read(Some(project));
            let running = |rows: &Vec<Row>| rows.iter().any(|r| r.state == JobState::Running);
            if rows.as_ref().is_ok_and(running) {
                break;
            }
            let next = match queue.claim_next(project, self.acting_on()) {
                Ok(Some(next)) => next,
                _ => break,
            };
            let claimed = next.job.clone();
            let _claim = OnPanic(|| queue.give_up_claim(project, &claimed));
            let wait = |why: String, leftover: Option<String>| {
                let _ = queue.put_back(project, &claimed, Some(why), leftover);
            };
            let rows = match rows {
                Ok(rows) => rows,
                Err(why) => {
                    wait(why, None);
                    break;
                }
            };
            let of_setup = |row: &Row| row.setup.as_deref() == Some(next.consent_id.as_str());
            if rows.iter().any(|row| row.to_judge() && of_setup(row)) {
                let _ = queue.reset_to_pending(project, &next.job);
                break;
            }
            let now = (self.clock)();
            let spec = job(&next.job);
            let consent = match self.queued_consent(&next) {
                Ok(consent) => consent,
                Err(why) => {
                    wait(why, None);
                    break;
                }
            };
            if let Err(err) = self.verify_queued_consent(&next, consent) {
                refuse_waiting(&store, project, spec, &err, now);
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "failed",
                    reason: Some("needs_consent"),
                    error: Some(err),
                });
                continue;
            }
            let Some(spec) = spec else {
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("that job is no longer in the catalogue".to_string()),
                });
                continue;
            };
            if next.rev != spec.rev {
                let err = "that job changed since the card was shown".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some(err),
                });
                continue;
            }
            match self.lesson_off(project, spec) {
                Ok(None) => {}
                Ok(Some(off)) => {
                    let err = off_error(spec, &off).message;
                    refuse_waiting(&store, project, Some(spec), &err, now);
                    self.drop_waiting(&queue, &next, &mut left);
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "skipped",
                        reason: Some("off"),
                        error: Some(err),
                    });
                    continue;
                }
                Err(why) => {
                    wait(why, None);
                    break;
                }
            }
            let root = Path::new(project);
            let card = match self.base_card(root) {
                Ok(card) => card,
                Err(why) => {
                    wait(why, None);
                    break;
                }
            };
            if !fits(spec, &card) {
                let err = "that job no longer fits the project".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some(err),
                });
                continue;
            }
            if store
                .get(project, &spec.id)
                .is_some_and(|row| job_taken(&row, now))
            {
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("already_taken"),
                    error: Some("that job is already running, asked or done".to_string()),
                });
                continue;
            }
            if asked_hash(spec, project, next.asked_project(), &card) != next.brief_hash {
                let err = "the job brief changed since the card was shown".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                self.drop_waiting(&queue, &next, &mut left);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some(err),
                });
                continue;
            }
            if !self.may_start(project, &next.job) {
                let _ = queue.reset_to_pending(project, &next.job);
                break;
            }
            match self.begin_job(project, spec, next.tool.as_deref(), Some(&next)) {
                Ok(_) => {
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "started",
                        reason: None,
                        error: None,
                    });
                    break;
                }
                Err(NoStart::Behind { leftover, .. }) => {
                    let _ = queue.put_back(project, &next.job, None, leftover);
                    break;
                }
                Err(NoStart::Later { error, leftover }) => {
                    wait(error, leftover);
                    break;
                }
                Err(NoStart::Never(err)) => {
                    self.drop_waiting(&queue, &next, &mut left);
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "failed",
                        reason: None,
                        error: Some(err.message),
                    });
                }
            }
        }
        for setup in left {
            self.note_setup_end(&setup);
        }
        outcomes
    }

    pub(crate) fn wait_behind(
        &self,
        root: &str,
        job: &'static Job,
        tool: Option<&str>,
        (setup, leftover): (&str, Option<String>),
    ) -> Result<Started, ApiError> {
        if let (Some(launcher), Some(_)) = (&self.mistakes.launcher, tool) {
            let _job = on_job(upgrade_of(root, job));
            let named = launcher.pick(tool);
            let known = named.or_else(|_| launcher.pick_with_room(tool));
            known
                .map_err(|why| for_card(ApiError::bad_request(why), t::inbox::refused_no_tool()))?;
        }
        let taken = self.queue_behind(root, job, setup, |asked| {
            asked.tool = tool.map(str::to_string);
            asked.leftover = leftover;
        });
        let waits = taken.map_err(|mut error| {
            error.message = t::settings::checks_upgrades_cannot_wait(&error.message);
            error
        })?;
        let mut outcomes = self.pump_setup_queue(root).into_iter();
        let dropped = outcomes.find(|one| one.job == job.id && one.state != "started");
        let row = self.upgrade_jobs()?.get(root, &job.id);
        let runs = row
            .as_ref()
            .is_some_and(|row| row.state == JobState::Running);
        match (row, dropped.and_then(|one| one.error)) {
            (Some(row), _) if runs => Ok(Started::Runs(Box::new(row))),
            (_, Some(why)) => Err(ApiError::bad_request(why)),
            (Some(row), None) if self.left_queue(root, &job.id) => Ok(Started::Runs(Box::new(row))),
            _ => Ok(Started::Waits(Box::new(waits))),
        }
    }

    fn queue_behind(
        &self,
        root: &str,
        job: &'static Job,
        setup: &str,
        with: impl FnOnce(&mut QueuedJob),
    ) -> Result<QueuedJob, ApiError> {
        let failed = |why: String| ApiError::internal(why);
        let queue = self.upgrades.setup_queue.as_ref();
        let queue = queue.ok_or_else(|| failed("no setup queue on this daemon".to_string()))?;
        let store = self.upgrade_jobs()?;
        let card = self.base_card(Path::new(root)).map_err(failed)?;
        let consent = self.upgrades.consent.get().and_then(Weak::upgrade);
        let named = consent
            .and_then(|consent| consent.find_row(setup).ok().flatten())
            .and_then(|card| card.change["project"].as_str().map(str::to_string))
            .filter(|named| project_of_worktree(named).as_deref() == Some(root));
        let hash = asked_hash(job, root, named.as_deref().unwrap_or(root), &card);
        let item = (job.id.clone(), job.rev, hash);
        let mut asked = QueuedJob::pending(root, setup, item, (self.clock)());
        asked.asked_for = named;
        with(&mut asked);
        let waiting = queue.queued_jobs(root).map_err(failed)?;
        if !waiting.contains(&job.id) {
            let consent = self.queued_consent(&asked).map_err(failed)?;
            self.verify_queued_consent(&asked, consent)
                .map_err(ApiError::bad_request)?;
        }
        store.queued(root, &job.id).map_err(failed)?;
        queue.keep(asked).map_err(failed)
    }

    pub(crate) fn after_job_ended(&self, project: &str, job_id: &str) {
        let waited = self
            .upgrades
            .setup_queue
            .as_ref()
            .and_then(|queue| queue.take(project, job_id).ok().flatten());
        if let Some(waited) = &waited {
            self.claim_for_setup(waited);
        }
        self.note_job_setup(project, job_id);
        let _ = self.pump_setup_queue(project);
    }

    pub(crate) fn resume_setup_queues(&self) {
        let Some(queue) = &self.upgrades.setup_queue else {
            return;
        };
        if queue.resumes.fetch_add(1, Ordering::SeqCst) > 0 {
            return;
        }
        let _release = OnPanic(|| queue.resumes.store(0, Ordering::SeqCst));
        loop {
            let asked = queue.resumes.load(Ordering::SeqCst);
            self.resume_once(queue);
            let done = queue
                .resumes
                .compare_exchange(asked, 0, Ordering::SeqCst, Ordering::SeqCst);
            if done.is_ok() {
                return;
            }
        }
    }

    fn resume_once(&self, queue: &SetupQueue) {
        let Ok(started) = queue.started_rows() else {
            return;
        };
        for row in started {
            self.recover_started_row(queue, &row);
        }
        let Ok(projects) = queue.pending_projects() else {
            return;
        };
        for project in projects {
            let _ = self.pump_setup_queue(&project);
        }
    }

    pub fn spawn_resume_setup_queues(self: &Arc<Self>) {
        if !self.acting_on() {
            return;
        }
        let ops = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("checks-setup-queue".to_string())
            .spawn(move || ops.resume_setup_queues());
    }
}
