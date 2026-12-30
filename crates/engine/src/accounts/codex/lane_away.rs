use super::lane_record::read_record;
use crate::delegate::options::Tool;
use crate::sessions::Agent;
use crate::tools::codex::copies::{lane_is_read, real_sessions, standing, Standing};
use crate::tools::codex::list::{rollout_session, rollouts};
use crate::transcript::codex::lineage;
use std::collections::{BTreeSet, HashMap, HashSet};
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
        [&self.lane, &self.shared]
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

struct LaneFile {
    session: String,
    lane: PathBuf,
    shared: PathBuf,
}

fn files_in(home: &Path, shared: &Path) -> Vec<LaneFile> {
    let Some(sessions) = real_sessions(home) else {
        return Vec::new();
    };
    let found = rollouts(&sessions, None, 0, MOST_FILES).into_iter();
    found
        .filter_map(|lane| {
            let session = rollout_session(lane.file_name()?.to_str()?)?.to_owned();
            let shared = shared.join(lane.strip_prefix(&sessions).ok()?);
            Some(LaneFile {
                session,
                lane,
                shared,
            })
        })
        .collect()
}

pub fn away_in(
    home: &Path,
    shared: &Path,
    recorded: &HashSet<String>,
    turn_here: impl Fn(&str) -> bool,
) -> Vec<AwayRollout> {
    files_in(home, shared)
        .into_iter()
        .filter(|file| recorded.contains(&file.session))
        .filter(|file| lane_is_read(&file.shared, &file.lane, turn_here(&file.session)))
        .map(|file| AwayRollout {
            session: file.session,
            lane: file.lane,
            shared: file.shared,
        })
        .collect()
}

pub fn left_in(home: &Path, shared: &Path, recorded: &HashSet<String>) -> BTreeSet<String> {
    let (mut left, mut apart) = (BTreeSet::new(), HashSet::new());
    let mut children: HashMap<String, (String, bool)> = HashMap::new();
    for file in files_in(home, shared) {
        let goes_on = standing(&file.shared, &file.lane).is_some_and(|s| s != Standing::Apart);
        if !recorded.contains(&file.session) {
            if let Some(line) = lineage(&file.lane.to_string_lossy()) {
                children.insert(file.session, (line.parent, goes_on));
            }
        } else if goes_on {
            left.insert(file.session);
        } else {
            apart.insert(file.session);
        }
    }
    for (parent, _) in children.values().filter(|(_, goes_on)| *goes_on) {
        let mut top = parent;
        for _ in 0..children.len() {
            match children.get(top) {
                Some((above, _)) => top = above,
                None => break,
            }
        }
        if recorded.contains(top) && !apart.contains(top) {
            left.insert(top.clone());
        }
    }
    left
}

pub fn away_rollouts(data_dir: &Path, state_dir: &Path, shared: &Path) -> Vec<AwayRollout> {
    let homes = folders_in(&lane_root(state_dir));
    if homes.iter().all(|home| real_sessions(home).is_none()) {
        return Vec::new();
    }
    let recorded = recorded_sessions(data_dir);
    if recorded.is_empty() {
        return Vec::new();
    }
    homes
        .iter()
        .flat_map(|home| away_in(home, shared, &recorded, |_| false))
        .collect()
}

pub fn rows_with_away(
    away: &[AwayRollout],
    listed: Vec<Agent>,
    read: impl Fn(&Path) -> Option<Agent>,
) -> Vec<Agent> {
    let mut rows: Vec<Agent> = Vec::new();
    for rollout in away {
        let Some(row) = rollout.places().find_map(&read) else {
            continue;
        };
        match rows.iter_mut().find(|known| known.id == row.id) {
            Some(known) if known.since_ms < row.since_ms => *known = row,
            Some(_) => {}
            None => rows.push(row),
        }
    }
    let own: HashSet<String> = rows.iter().map(|row| row.id.clone()).collect();
    rows.extend(listed.into_iter().filter(|row| !own.contains(&row.id)));
    rows
}
