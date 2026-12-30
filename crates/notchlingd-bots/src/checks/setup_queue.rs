use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::job_taken;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::upgrades::{fits, job, JobState, VERSION};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    pub queued_ms: i64,
    #[serde(default)]
    pub state: QueueState,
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

    fn read(&self) -> Vec<QueuedJob> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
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

    pub fn queued_jobs(&self, project: &str) -> BTreeSet<String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
            .into_iter()
            .filter(|r| r.project == project)
            .map(|r| r.job)
            .collect()
    }

    pub fn enqueue(
        &self,
        project: &str,
        items: Vec<(String, u32, String)>,
        now_ms: i64,
    ) -> Result<Vec<String>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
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
                queued_ms: now_ms,
                state: QueueState::Pending,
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
        let mut rows = self.read();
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

    pub fn remove(&self, project: &str, job_id: &str) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|r| !(r.project == project && r.job == job_id));
        if rows.len() != before {
            self.write(&rows)?;
        }
        Ok(())
    }

    pub fn recover_on_start(&self) -> Result<Vec<String>, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|r| r.state != QueueState::Started);
        if rows.len() != before {
            self.write(&rows)?;
        }
        let mut projects = BTreeSet::new();
        for row in rows {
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

impl ChecksOps {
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
        if launcher.runner.get().is_none() || launcher.worktrees.get().is_none() {
            return outcomes;
        }
        loop {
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
            let Some(spec) = job(&next.job) else {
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
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("that job changed since the card was shown".to_string()),
                });
                continue;
            }
            let root = Path::new(project);
            let card = self.base_card(root);
            if !fits(spec, &card) {
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("that job no longer fits the project".to_string()),
                });
                continue;
            }
            let now = (self.clock)();
            if store
                .get(project, &spec.id)
                .is_some_and(|row| job_taken(&row, now))
            {
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("that job is already running, asked or done".to_string()),
                });
                continue;
            }
            let packages = notchling_work::checks::upgrades::packages_for(spec, &card);
            let map = crate::checks_mistakes::map_of(project);
            let text =
                notchling_work::checks::upgrades::brief(spec, project, &packages, map.as_deref());
            if sha256_hex(text.as_bytes()) != next.brief_hash {
                let _ = queue.remove(project, &next.job);
                outcomes.push(QueueOutcome {
                    job: next.job,
                    state: "skipped",
                    reason: Some("stale"),
                    error: Some("the job brief changed since the card was shown".to_string()),
                });
                continue;
            }
            match self.start_job(project, spec, None) {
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
        let Some(queue) = &self.upgrades.setup_queue else {
            return;
        };
        let Ok(projects) = queue.recover_on_start() else {
            return;
        };
        for project in projects {
            let _ = self.pump_setup_queue(&project);
        }
    }
}
