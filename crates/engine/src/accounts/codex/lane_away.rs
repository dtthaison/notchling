use super::lane_pending::real_sessions;
use super::lane_record::read_record;
use crate::delegate::options::Tool;
use crate::tools::codex::list::{rollout_session, rollouts};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MOST_FILES: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwayRollout {
    pub session: String,
    pub lane: PathBuf,
    pub shared: PathBuf,
}

impl AwayRollout {
    pub fn places(&self) -> impl Iterator<Item = &Path> {
        [&self.shared, &self.lane, &self.shared]
            .into_iter()
            .map(PathBuf::as_path)
            .filter(|path| path.is_file())
    }
}

pub fn lane_root(state_dir: &Path) -> PathBuf {
    state_dir.join(format!("{}-lanes", Tool::Codex.raw()))
}

pub fn folders_in(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn recorded_sessions(data_dir: &Path) -> HashSet<String> {
    let record = read_record(data_dir);
    let broken = record.broken.into_iter().map(|broken| broken.readable);
    let entries = record.sessions.into_iter().chain(broken);
    entries.map(|entry| entry.session).collect()
}

pub fn away_in(home: &Path, shared: &Path, recorded: &HashSet<String>) -> Vec<AwayRollout> {
    let Some(sessions) = real_sessions(home) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for lane in rollouts(&sessions, None, 0, MOST_FILES) {
        let named = lane.file_name().and_then(|name| name.to_str());
        let Some(session) = named.and_then(rollout_session) else {
            continue;
        };
        if !recorded.contains(session) {
            continue;
        }
        let Ok(place) = lane.strip_prefix(&sessions) else {
            continue;
        };
        let shared = shared.join(place);
        if !shared.exists() {
            found.push(AwayRollout {
                session: session.to_owned(),
                shared,
                lane,
            });
        }
    }
    found
}

pub fn away_rollouts(data_dir: &Path, state_dir: &Path, shared: &Path) -> Vec<AwayRollout> {
    let recorded = recorded_sessions(data_dir);
    if recorded.is_empty() {
        return Vec::new();
    }
    folders_in(&lane_root(state_dir))
        .iter()
        .flat_map(|home| away_in(home, shared, &recorded))
        .collect()
}
