use super::history::{open_read_no_follow, stat_no_follow, FileStat, StageError};
use super::list::find_rollout;
use crate::transcript::same_start::{same_bytes, LAST_WORDS};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MOST_KEPT: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    OnlyLane,
    Ahead,
    Same,
    Behind,
    Apart,
}

#[derive(Clone, Copy)]
struct Seen {
    shared: FileStat,
    lane: FileStat,
    alike: bool,
}

impl Seen {
    fn upto(&self) -> u64 {
        self.shared.len.min(self.lane.len)
    }

    fn known_upto(&self, now: &Seen) -> u64 {
        let grew = self.alike
            && self.shared == now.shared
            && self.lane.same_file(&now.lane)
            && self.lane.len <= now.lane.len
            && self.upto() == now.upto();
        if grew {
            self.upto().saturating_sub(LAST_WORDS)
        } else {
            0
        }
    }
}

type Kept = HashMap<(PathBuf, PathBuf), Seen>;

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn alike_between(shared: &Path, lane: &Path, from: u64, upto: u64) -> Option<bool> {
    let mut one = open_read_no_follow(shared).ok()?;
    let mut two = open_read_no_follow(lane).ok()?;
    same_bytes(&mut one, &mut two, from, upto).ok()
}

fn begin_alike(shared: &Path, lane: &Path, stats: (FileStat, FileStat)) -> bool {
    let lock = || kept().lock().unwrap_or_else(|e| e.into_inner());
    let key = (shared.to_path_buf(), lane.to_path_buf());
    let mut now = Seen {
        shared: stats.0,
        lane: stats.1,
        alike: false,
    };
    let known = lock().get(&key).copied();
    if let Some(known) = known.filter(|known| (known.shared, known.lane) == stats) {
        return known.alike;
    }
    let from = known.map_or(0, |known| known.known_upto(&now));
    let alike = alike_between(shared, lane, from, now.upto());
    let mut kept = lock();
    let Some(alike) = alike else {
        kept.remove(&key);
        return false;
    };
    if kept.len() >= MOST_KEPT && !kept.contains_key(&key) {
        kept.clear();
    }
    now.alike = alike;
    kept.insert(key, now);
    alike
}

pub fn standing(shared: &Path, lane: &Path) -> Option<Standing> {
    let there = stat_no_follow(lane).ok()?;
    let home = match stat_no_follow(shared) {
        Ok(home) => home,
        Err(StageError::Missing) => return Some(Standing::OnlyLane),
        Err(_) => return Some(Standing::Apart),
    };
    if !begin_alike(shared, lane, (home, there)) {
        return Some(Standing::Apart);
    }
    Some(match there.len.cmp(&home.len) {
        std::cmp::Ordering::Greater => Standing::Ahead,
        std::cmp::Ordering::Equal => Standing::Same,
        std::cmp::Ordering::Less => Standing::Behind,
    })
}

pub fn lane_is_read(shared: &Path, lane: &Path, turn_here: bool) -> bool {
    if turn_here && stat_no_follow(lane).is_ok() {
        return true;
    }
    matches!(
        standing(shared, lane),
        Some(Standing::OnlyLane | Standing::Ahead)
    )
}

pub fn real_sessions(lane_home: &Path) -> Option<PathBuf> {
    let sessions = lane_home.join("sessions");
    std::fs::symlink_metadata(&sessions)
        .is_ok_and(|meta| meta.is_dir())
        .then_some(sessions)
}

pub struct Places<'a> {
    pub shared_sessions: &'a Path,
    pub lane_homes: &'a [PathBuf],
    pub turn_home: Option<&'a Path>,
}

fn now_of(home: &Path, lanes: impl Iterator<Item = (PathBuf, bool)>) -> PathBuf {
    let long = |lane: &Path| std::fs::metadata(lane).map_or(0, |meta| meta.len());
    lanes
        .filter(|(lane, turn_here)| lane_is_read(home, lane, *turn_here))
        .max_by_key(|(lane, turn_here)| (*turn_here, long(lane)))
        .map_or_else(|| home.to_path_buf(), |(lane, _)| lane)
}

pub fn rollout_now(places: &Places, session: &str) -> Option<PathBuf> {
    let turn_sessions = places.turn_home.and_then(real_sessions);
    let lanes = || places.lane_homes.iter().filter_map(|h| real_sessions(h));
    let home = find_rollout(places.shared_sessions, session);
    let Some(home) = home else {
        return turn_sessions
            .into_iter()
            .chain(lanes())
            .find_map(|sessions| find_rollout(&sessions, session))
            .or_else(|| find_rollout(places.shared_sessions, session));
    };
    let Ok(place) = home.strip_prefix(places.shared_sessions) else {
        return Some(home);
    };
    let of_turn = turn_sessions.map(|sessions| (sessions.join(place), true));
    let others = lanes().map(|sessions| (sessions.join(place), false));
    Some(now_of(&home, of_turn.into_iter().chain(others)))
}

fn split(file: &Path) -> Option<(&Path, &Path)> {
    let sessions = file.ancestors().nth(4)?;
    Some((sessions, file.strip_prefix(sessions).ok()?))
}

pub fn home_of(shared_sessions: &Path, lane_file: &Path) -> Option<PathBuf> {
    let (sessions, place) = split(lane_file)?;
    let home = shared_sessions.join(place);
    (sessions != shared_sessions && home.is_file()).then_some(home)
}

pub fn named_now(shared_sessions: &Path, listed: &Path, told: &Path, turn_here: bool) -> PathBuf {
    if listed == told || !told.is_file() {
        return listed.to_path_buf();
    }
    if !listed.is_file() {
        return told.to_path_buf();
    }
    let place = |file| split(file).map(|(_, place)| place);
    let Some(place) = place(listed).filter(|here| place(told) == Some(*here)) else {
        return listed.to_path_buf();
    };
    let home = shared_sessions.join(place);
    let lanes = [listed, told].into_iter().filter(|file| *file != home);
    let of_turn = |lane: &Path| turn_here && lane == told;
    now_of(&home, lanes.map(|lane| (lane.to_path_buf(), of_turn(lane))))
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
