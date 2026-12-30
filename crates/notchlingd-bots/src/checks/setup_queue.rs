use crate::checks_mistakes_build::{folder_for, local_clone, BASE};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{job_taken, project_key};
use notchling_engine::consent::{AnswerOn, State as ConsentState, CHECKS_SETUP};
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::ledger::BuildState;
use notchling_work::checks::upgrades::{branch_for, fits, job, Job, JobState, Jobs, VERSION};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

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
    pub folder: Option<String>,
}

pub struct SetupQueue {
    path: PathBuf,
    lock: Mutex<()>,
}

impl SetupQueue {
    pub fn new(data_dir: &Path) -> SetupQueue {
        SetupQueue {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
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
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self
            .read()?
            .into_iter()
            .filter(|r| r.project == project)
            .map(|r| r.job)
            .collect())
    }

    pub fn waiting(&self, project: Option<&str>) -> Result<Vec<QueuedJob>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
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
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        let mut added = Vec::new();
        for (job_id, rev, brief_hash) in items {
            if rows.iter().any(|r| r.project == project && r.job == job_id) {
                continue;
            }
            rows.push(QueuedJob {
                project: project.to_string(),
                job: job_id.clone(),
                rev,
                brief_hash,
                consent_id: consent_id.to_string(),
                queued_ms: now_ms,
                state: QueueState::Pending,
                branch: None,
                folder: None,
            });
            added.push(job_id);
        }
        if !added.is_empty() {
            self.write(&rows)?;
        }
        Ok(added)
    }

    pub fn claim_next(&self, project: &str) -> Result<Option<QueuedJob>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        if rows
            .iter()
            .any(|r| r.project == project && r.state == QueueState::Started)
        {
            return Ok(None);
        }
        let Some(pos) = rows
            .iter()
            .position(|r| r.project == project && r.state == QueueState::Pending)
        else {
            return Ok(None);
        };
        rows[pos].state = QueueState::Started;
        let next = rows[pos].clone();
        self.write(&rows)?;
        Ok(Some(next))
    }

    pub fn set_worktree(
        &self,
        project: &str,
        job_id: &str,
        branch: &str,
        folder: &Path,
    ) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        let Some(row) = rows
            .iter_mut()
            .find(|r| r.project == project && r.job == job_id && r.state == QueueState::Started)
        else {
            return Ok(());
        };
        row.branch = Some(branch.to_string());
        row.folder = Some(folder.display().to_string());
        self.write(&rows)
    }

    pub fn reset_to_pending(&self, project: &str, job_id: &str) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        let Some(row) = rows
            .iter_mut()
            .find(|r| r.project == project && r.job == job_id && r.state == QueueState::Started)
        else {
            return Ok(());
        };
        row.state = QueueState::Pending;
        row.branch = None;
        row.folder = None;
        self.write(&rows)
    }

    pub fn remove(&self, project: &str, job_id: &str) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read()?;
        let before = rows.len();
        rows.retain(|r| !(r.project == project && r.job == job_id));
        if rows.len() != before {
            self.write(&rows)?;
        }
        Ok(())
    }

    pub fn started_rows(&self) -> Result<Vec<QueuedJob>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self
            .read()?
            .into_iter()
            .filter(|r| r.state == QueueState::Started)
            .collect())
    }

    pub fn pending_projects(&self) -> Result<Vec<String>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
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

fn is_job_branch(job_id: &str, branch: &str) -> bool {
    let base = branch_for(job_id);
    if branch == base {
        return true;
    }
    branch
        .strip_prefix(&base)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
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

fn part_matches_row(part: &Value, row: &QueuedJob) -> bool {
    part["kind"] == "job"
        && part["job"].as_str() == Some(row.job.as_str())
        && part["rev"].as_u64() == Some(u64::from(row.rev))
        && part["hash"].as_str() == Some(row.brief_hash.as_str())
}

impl ChecksOps {
    fn acting_on(&self) -> bool {
        self.gate.link.get().is_some_and(|link| (link.acting)())
    }

    fn verify_queued_consent(&self, row: &QueuedJob) -> Result<(), String> {
        if row.consent_id.trim().is_empty() {
            return Err("that waiting job has no consent id".to_string());
        }
        let consent_ops = self
            .upgrades
            .consent
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| "no consent store on this daemon".to_string())?;
        let consent = consent_ops
            .find_row(&row.consent_id)
            .map_err(|e| e.message)?
            .ok_or_else(|| "that waiting job's consent card was not found".to_string())?;
        if consent.kind != CHECKS_SETUP || consent.change["action"] != "setup_parts" {
            return Err("that waiting job's consent card is for something else".to_string());
        }
        if !matches!(
            consent.state,
            ConsentState::Applying | ConsentState::Applied
        ) {
            return Err("that waiting job's consent card was not allowed".to_string());
        }
        if consent.by.as_deref() != Some("mac") || consent.answer_on != AnswerOn::Mac {
            return Err("that waiting job's consent card was not allowed on this Mac".to_string());
        }
        if consent.change["project"].as_str() != Some(row.project.as_str())
            || consent.target != format!("{}#setup", row.project)
        {
            return Err("that waiting job's consent card is for another project".to_string());
        }
        let part_id = consent
            .parts
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|parts| parts.iter().find(|p| part_matches_row(p, row)))
            .and_then(|p| p["id"].as_str())
            .ok_or_else(|| {
                "that waiting job, revision or brief hash is not on the consent card".to_string()
            })?;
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

    fn builder_running_in(&self, branch: &str, folder: &Path) -> bool {
        if let Some(store) = &self.upgrades.jobs {
            let hit = store.rows(None).into_iter().any(|row| {
                row.state == JobState::Running
                    && row
                        .builder
                        .as_ref()
                        .is_some_and(|b| b.branch == branch || Path::new(&b.folder) == folder)
            });
            if hit {
                return true;
            }
        }
        if let Some(ledger) = &self.mistakes.ledger {
            let hit = ledger.rows(None).into_iter().any(|row| {
                row.builder.as_ref().is_some_and(|b| {
                    b.state == BuildState::Running
                        && (b.branch == branch || Path::new(&b.folder) == folder)
                })
            });
            if hit {
                return true;
            }
        }
        false
    }

    fn recover_started_row(&self, queue: &SetupQueue, row: &QueuedJob) {
        let Some(store) = self.upgrades.jobs.clone() else {
            return;
        };
        let now = (self.clock)();
        let spec = job(&row.job);
        if let Some(existing) = store.get(&row.project, &row.job) {
            let already_launched = existing.builder.as_ref().is_some_and(|b| {
                b.started_ms > row.queued_ms
                    || (b.started_ms == row.queued_ms
                        && row.branch.as_deref() == Some(b.branch.as_str()))
            });
            if already_launched {
                let _ = queue.remove(&row.project, &row.job);
                return;
            }
        }
        let Some(data_dir) = self.upgrades.data_dir.clone() else {
            return;
        };
        let branch = row.branch.clone().unwrap_or_else(|| branch_for(&row.job));
        if !is_job_branch(&row.job, &branch) {
            let err = format!("refused to remove unexpected leftover branch {branch}");
            refuse_waiting(&store, &row.project, spec, &err, now);
            let _ = queue.remove(&row.project, &row.job);
            return;
        }
        let folder = folder_for(
            &data_dir,
            &format!("{}-{branch}", project_key(&row.project)),
        );
        if let Some(saved_folder) = &row.folder {
            if Path::new(saved_folder) != folder.as_path() {
                let err = format!("refused to remove unexpected leftover folder {saved_folder}");
                refuse_waiting(&store, &row.project, spec, &err, now);
                let _ = queue.remove(&row.project, &row.job);
                return;
            }
        }
        if self.builder_running_in(&branch, &folder) {
            let err = format!("a builder is running in {branch}, so nothing was removed");
            refuse_waiting(&store, &row.project, spec, &err, now);
            let _ = queue.remove(&row.project, &row.job);
            return;
        }
        let worktrees = self
            .mistakes
            .launcher
            .as_ref()
            .and_then(|l| l.worktrees.get().cloned());
        let project_path = Path::new(&row.project);
        let clone = local_clone(project_path);
        if let Some(trees) = worktrees {
            let clone_ref = clone.as_deref().unwrap_or(project_path);
            if trees.busy(clone_ref, &branch, &folder) {
                let err = format!("a builder is using {branch} in another worktree");
                refuse_waiting(&store, &row.project, spec, &err, now);
                let _ = queue.remove(&row.project, &row.job);
                return;
            }
            let branch_exists = clone
                .as_deref()
                .is_some_and(|c| trees.branch_exists(c, &branch));
            if branch_exists {
                match trees.commits_beyond(clone_ref, &branch, BASE) {
                    Ok(0) => {}
                    Ok(count) => {
                        let err = format!(
                            "leftover branch {branch} holds {count} commit(s) beyond {BASE}"
                        );
                        refuse_waiting(&store, &row.project, spec, &err, now);
                        let _ = queue.remove(&row.project, &row.job);
                        return;
                    }
                    Err(e) => {
                        let err = format!("could not check leftover branch {branch}: {e}");
                        refuse_waiting(&store, &row.project, spec, &err, now);
                        let _ = queue.remove(&row.project, &row.job);
                        return;
                    }
                }
            }
            if branch_exists || folder.exists() {
                if let Err(e) = trees.remove(clone_ref, &branch, &folder) {
                    let err = format!("could not remove leftover branch or folder {branch}: {e}");
                    refuse_waiting(&store, &row.project, spec, &err, now);
                    let _ = queue.remove(&row.project, &row.job);
                    return;
                }
            }
        }
        let _ = queue.reset_to_pending(&row.project, &row.job);
    }

    pub(crate) fn pump_setup_queue(&self, project: &str) -> Vec<QueueOutcome> {
        let mut outcomes = Vec::new();
        if !self.acting_on() {
            return outcomes;
        }
        let Some(queue) = self.upgrades.setup_queue.clone() else {
            return outcomes;
        };
        let Some(store) = self.upgrades.jobs.clone() else {
            return outcomes;
        };
        let Some(launcher) = self.mistakes.launcher.clone() else {
            return outcomes;
        };
        if launcher.runner.get().is_none() || launcher.worktrees.get().is_none() {
            return outcomes;
        }
        loop {
            if !self.acting_on() {
                break;
            }
            if store
                .rows(Some(project))
                .iter()
                .any(|r| r.state == JobState::Running)
            {
                break;
            }
            let next = match queue.claim_next(project) {
                Ok(Some(next)) => next,
                _ => break,
            };
            let now = (self.clock)();
            let spec = job(&next.job);
            if let Err(err) = self.verify_queued_consent(&next) {
                refuse_waiting(&store, project, spec, &err, now);
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "failed",
                    reason: Some("needs_consent"),
                    error: Some(err),
                });
                continue;
            }
            let Some(spec) = spec else {
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("that job is no longer in the catalogue".to_string()),
                });
                continue;
            };
            if next.rev != VERSION {
                let err = "that job changed since the card was shown".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some(err),
                });
                continue;
            }
            let root = Path::new(project);
            let card = self.base_card(root);
            if !fits(spec, &card) {
                let err = "that job no longer fits the project".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                let _ = queue.remove(project, &next.job);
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
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("already_taken"),
                    error: Some("that job is already running, asked or done".to_string()),
                });
                continue;
            }
            let packages = notchling_work::checks::upgrades::packages_for(spec, &card);
            let map = crate::checks_mistakes::map_of(project);
            let text =
                notchling_work::checks::upgrades::brief(spec, project, &packages, map.as_deref());
            if sha256_hex(text.as_bytes()) != next.brief_hash {
                let err = "the job brief changed since the card was shown".to_string();
                refuse_waiting(&store, project, Some(spec), &err, now);
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some(err),
                });
                continue;
            }
            if !self.acting_on() {
                let _ = queue.reset_to_pending(project, &next.job);
                break;
            }
            match self.start_job_with_hash(project, spec, None, Some(&next.brief_hash), true) {
                Ok(row) if row.state == JobState::Running => {
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "started",
                        reason: None,
                        error: None,
                    });
                    break;
                }
                Ok(row) => {
                    let _ = queue.remove(project, &next.job);
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "failed",
                        reason: None,
                        error: row.error,
                    });
                }
                Err(err) => {
                    let _ = queue.remove(project, &next.job);
                    outcomes.push(QueueOutcome {
                        job: next.job,
                        state: "failed",
                        reason: None,
                        error: Some(err.message),
                    });
                }
            }
        }
        outcomes
    }

    pub(crate) fn after_job_ended(&self, project: &str, job_id: &str) {
        if let Some(queue) = &self.upgrades.setup_queue {
            let _ = queue.remove(project, job_id);
        }
        let _ = self.pump_setup_queue(project);
    }

    pub(crate) fn resume_setup_queues(&self) {
        if !self.acting_on() {
            return;
        }
        let Some(queue) = self.upgrades.setup_queue.clone() else {
            return;
        };
        let Ok(started) = queue.started_rows() else {
            return;
        };
        for row in started {
            self.recover_started_row(&queue, &row);
        }
        let Ok(projects) = queue.pending_projects() else {
            return;
        };
        for project in projects {
            if !self.acting_on() {
                break;
            }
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
