use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const FILE_NAME: &str = "delegate-claude-jobs.json";
pub const MARGIN_SECS: f64 = 300.0;

static WRITE: Mutex<()> = Mutex::new(());
static COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub account: String,
    pub email: String,
    pub lane: Option<String>,
    pub opened: bool,
    pub started: f64,
    pub deadline: f64,
}

impl Job {
    pub fn is_stale(&self, now: f64) -> bool {
        now > self.deadline + MARGIN_SECS
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ended {
    pub jobs: Vec<Job>,
    pub close: Vec<String>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn new_id(now: f64) -> String {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("dj-{}-{}-{n}", (now * 1000.0) as u64, std::process::id())
}

pub fn load(file: &Path) -> Vec<Job> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(file: &Path, jobs: &[Job]) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string(jobs).map_err(std::io::Error::other)?;
    let temp = file.with_extension("json.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, file)
}

fn guard() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn owns_lane(file: &Path, lane: &str) -> bool {
    let _guard = guard();
    load(file)
        .iter()
        .any(|j| j.opened && j.lane.as_deref() == Some(lane))
}

pub fn begin(file: &Path, job: Job) -> std::io::Result<()> {
    let _guard = guard();
    let mut jobs = load(file);
    jobs.push(job);
    save(file, &jobs)
}

fn lanes_to_close(gone: &[Job], rest: &[Job]) -> Vec<String> {
    let mut close: Vec<String> = Vec::new();
    for job in gone.iter().filter(|j| j.opened) {
        let Some(lane) = &job.lane else { continue };
        let used = rest.iter().any(|j| j.lane.as_ref() == Some(lane));
        if !used && !close.contains(lane) {
            close.push(lane.clone());
        }
    }
    close
}

pub fn finish(file: &Path, id: &str) -> std::io::Result<Option<(Job, Vec<String>)>> {
    let _guard = guard();
    let mut rest = load(file);
    let Some(at) = rest.iter().position(|j| j.id == id) else {
        return Ok(None);
    };
    let job = rest.remove(at);
    save(file, &rest)?;
    let close = lanes_to_close(std::slice::from_ref(&job), &rest);
    Ok(Some((job, close)))
}

pub fn sweep(file: &Path, now: f64) -> std::io::Result<Ended> {
    let _guard = guard();
    let jobs = load(file);
    if !jobs.iter().any(|j| j.is_stale(now)) {
        return Ok(Ended::default());
    }
    let (gone, rest): (Vec<Job>, Vec<Job>) = jobs.into_iter().partition(|j| j.is_stale(now));
    save(file, &rest)?;
    Ok(Ended {
        close: lanes_to_close(&gone, &rest),
        jobs: gone,
    })
}

pub fn main_login_busy(file: &Path, now: f64) -> bool {
    load(file)
        .iter()
        .any(|j| j.lane.is_none() && !j.is_stale(now))
}

#[cfg(test)]
#[path = "claude_jobs_tests.rs"]
mod tests;
