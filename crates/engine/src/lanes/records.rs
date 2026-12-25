use super::{io, Lane, LaneError, LaneStore};
use crate::accounts::json_splice::set_top_level;
use crate::sessions::jobs::read_jobs;
use crate::sessions::{lane_jobs, LaneJob, Probes};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn conversation(state: &Value) -> Option<&str> {
    ["resumeSessionId", "sessionId"]
        .into_iter()
        .find_map(|key| state.get(key).and_then(Value::as_str))
        .filter(|id| !id.is_empty())
}

fn point_at_main(state_file: &Path, lane: &Path, main_dir: &Path) -> Result<(), LaneError> {
    let text = fs::read_to_string(state_file).map_err(io)?;
    let state: Value = serde_json::from_str(&text).unwrap_or_default();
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

impl LaneStore {
    pub fn jobs(&self, lane: &Lane) -> Result<Vec<LaneJob>, LaneError> {
        let mut others: Vec<PathBuf> = self.all().iter().map(|l| l.path.clone().into()).collect();
        others.push(self.main_dir.clone());
        lane_jobs(&lane.path, &others, Probes::from_proc().is_alive).map_err(io)
    }

    pub fn keep_records(
        &self,
        lane: &Lane,
        went_on: &[String],
        now_secs: u64,
    ) -> Result<(), LaneError> {
        let dir = self.own_folder(lane)?;
        let here = dir.join("jobs");
        let main = self.main_dir.join("jobs");
        let known = read_jobs(&self.main_dir);
        for job in self.jobs(lane)? {
            let from = here.join(&job.id);
            let file = from.join("state.json");
            if went_on.contains(&job.id) || !file.exists() {
                continue;
            }
            let talk = job.state.as_ref().and_then(conversation);
            if talk.is_some() && known.values().any(|other| conversation(other) == talk) {
                continue;
            }
            let to = main.join(&job.id);
            if job.state.is_some() && fs::symlink_metadata(&to).is_err() {
                notchling_platform::files::ensure_private_dir(&main).map_err(io)?;
                point_at_main(&file, &dir, &self.main_dir)?;
                fs::rename(&from, &to).map_err(io)?;
            } else {
                let aside = self.kept_folder(&dir, now_secs).join("jobs");
                fs::create_dir_all(&aside).map_err(io)?;
                fs::rename(&from, aside.join(&job.id)).map_err(io)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
