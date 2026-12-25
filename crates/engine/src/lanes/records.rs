use super::{io, Lane, LaneError, LaneStore};
use crate::accounts::json_splice::set_top_level;
use crate::sessions::fresh::{by_pid, ProcessOf};
use crate::sessions::jobs::{rank, read_jobs};
use crate::sessions::{lane_jobs, live_jobs, same_session, terminal_runs, LaneJob};
use crate::transcript::util::parse_object;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct Leaving<'a> {
    pub moving: &'a [String],
    pub went_on: &'a [String],
    pub terminals_stay: bool,
    pub process: ProcessOf,
    pub now_secs: u64,
}

impl Leaving<'static> {
    pub fn at(now_secs: u64) -> Leaving<'static> {
        Leaving {
            moving: &[],
            went_on: &[],
            terminals_stay: false,
            process: by_pid,
            now_secs,
        }
    }
}

impl Leaving<'_> {
    fn held_by(&self, job: &LaneJob) -> bool {
        if self.went_on.contains(&job.id) {
            return false;
        }
        job.runs || (job.going && !self.moving.contains(&job.id))
    }
}

fn conversation(state: &Value) -> Option<&str> {
    ["resumeSessionId", "sessionId"]
        .into_iter()
        .find_map(|key| state.get(key).and_then(Value::as_str))
        .filter(|id| !id.is_empty())
}

fn point_at_main(state_file: &Path, lane: &Path, main_dir: &Path) -> Result<(), LaneError> {
    let text = fs::read_to_string(state_file).map_err(io)?;
    let state = parse_object(text.as_bytes()).unwrap_or_default();
    let Some(link) = state.get("linkScanPath").and_then(Value::as_str) else {
        return Ok(());
    };
    let Ok(rest) = Path::new(link).strip_prefix(lane) else {
        return Ok(());
    };
    let there = Value::from(main_dir.join(rest).to_string_lossy().into_owned());
    let out = set_top_level(&text, "linkScanPath", &there)
        .map_err(|e| LaneError::BadConfig(e.to_string()))?;
    notchling_platform::files::write_private_no_follow(state_file, out.as_bytes()).map_err(io)
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_link(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::copy(from, to).map(|_| ())
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        return copy_link(from, to);
    }
    if kind.is_file() {
        return fs::copy(from, to).map(|_| ());
    }
    if !kind.is_dir() {
        return Ok(());
    }
    notchling_platform::files::ensure_private_dir(to).map_err(std::io::Error::other)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

type Rename<'a> = &'a dyn Fn(&Path, &Path) -> std::io::Result<()>;

fn carry_with(rename: Rename, from: &Path, to: &Path) -> std::io::Result<()> {
    match rename(from, to) {
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {}
        done => return done,
    }
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let part = to.with_file_name(format!(".{name}.part"));
    let _ = fs::remove_dir_all(&part);
    if let Err(e) = copy_all(from, &part).and_then(|()| fs::rename(&part, to)) {
        let _ = fs::remove_dir_all(&part);
        return Err(e);
    }
    fs::remove_dir_all(from)
}

fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    carry_with(&|from, to| fs::rename(from, to), from, to)
}

impl LaneStore {
    pub fn jobs(&self, lane: &Lane, process: ProcessOf) -> Result<Vec<LaneJob>, LaneError> {
        let mut others: Vec<PathBuf> = self.all().iter().map(|l| l.path.clone().into()).collect();
        others.push(self.main_dir.clone());
        lane_jobs(&lane.path, &others, &process).map_err(io)
    }

    fn set_aside(&self, lane_dir: &Path, record: &Path, now: u64) -> Result<PathBuf, LaneError> {
        let aside = self.kept_folder(lane_dir, now).join("jobs");
        notchling_platform::files::ensure_private_dir(&aside).map_err(io)?;
        let id = record.file_name().unwrap_or_default().to_string_lossy();
        let mut to = aside.join(&*id);
        let mut n = 2;
        while fs::symlink_metadata(&to).is_ok() {
            to = aside.join(format!("{id}-{n}"));
            n += 1;
        }
        carry(record, &to).map_err(io)?;
        Ok(to)
    }

    fn name_of(&self, job: &LaneJob) -> String {
        let kept = || read_jobs(&self.main_dir).remove(&job.id);
        let state = job.state.clone().or_else(kept);
        let known = LaneJob {
            state,
            ..job.clone()
        };
        known.name().to_string()
    }

    pub fn jobs_to_keep(&self, lane: &Lane, leaving: &Leaving) -> Result<Vec<LaneJob>, LaneError> {
        let jobs = self.jobs(lane, leaving.process)?;
        let held = jobs.iter().filter(|job| leaving.held_by(job));
        let held: Vec<String> = held.map(|job| self.name_of(job)).collect();
        if !held.is_empty() {
            return Err(LaneError::Held {
                lane: lane.name.clone(),
                names: held.join(", "),
            });
        }
        if !leaving.terminals_stay && terminal_runs(Path::new(&lane.path), &leaving.process) {
            return Err(LaneError::InUse);
        }
        Ok(jobs)
    }

    pub fn keep_records(&self, lane: &Lane, leaving: &Leaving) -> Result<(), LaneError> {
        let dir = self.own_folder(lane)?;
        let jobs = self.jobs_to_keep(lane, leaving)?;
        let main = self.main_dir.join("jobs");
        let known = read_jobs(&self.main_dir);
        let running = live_jobs(&self.main_dir, &leaving.process);
        for job in &jobs {
            let from = dir.join("jobs").join(&job.id);
            let file = from.join("state.json");
            if leaving.went_on.contains(&job.id) || !file.exists() {
                continue;
            }
            let Some(state) = &job.state else {
                self.set_aside(&dir, &from, leaving.now_secs)?;
                continue;
            };
            let talk = conversation(state);
            let same = |other: &Value| {
                same_session(state, other) || (talk.is_some() && conversation(other) == talk)
            };
            let newer_there = known
                .values()
                .any(|other| same(other) && rank(other).updated_ms >= rank(state).updated_ms);
            let to = main.join(&job.id);
            let taken = fs::symlink_metadata(&to).is_ok();
            let replaces = known.get(&job.id).is_some_and(same) && !running.contains(&job.id);
            if newer_there || (taken && !replaces) {
                self.set_aside(&dir, &from, leaving.now_secs)?;
                continue;
            }
            notchling_platform::files::ensure_private_dir(&main).map_err(io)?;
            point_at_main(&file, &dir, &self.main_dir)?;
            let older = match taken {
                true => Some(self.set_aside(&dir, &to, leaving.now_secs)?),
                false => None,
            };
            if let Err(e) = carry(&from, &to) {
                if let Some(older) = older {
                    let _ = carry(&older, &to);
                }
                return Err(io(e));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
