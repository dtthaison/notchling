use super::history::{open_read_no_follow, stat_no_follow, FileStat, StageError};
use super::list::find_rollout;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const CHUNK: usize = 64 * 1024;
const LAST_WORDS: u64 = 4 * 1024;
const MOST_KEPT: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    OnlyLane,
    Ahead,
    Same,
    Behind,
    Apart,
}

#[derive(Clone, Copy)]
struct Alike {
    shared: FileStat,
    lane: FileStat,
    upto: u64,
}

type Kept = HashMap<(PathBuf, PathBuf), Alike>;

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn fill(file: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        match file.read(&mut buf[done..])? {
            0 => break,
            n => done += n,
        }
    }
    Ok(done)
}

fn alike_between(shared: &Path, lane: &Path, from: u64, upto: u64) -> Option<bool> {
    let mut one = open_read_no_follow(shared).ok()?;
    let mut two = open_read_no_follow(lane).ok()?;
    one.seek(SeekFrom::Start(from)).ok()?;
    two.seek(SeekFrom::Start(from)).ok()?;
    let mut left = upto.saturating_sub(from);
    let (mut a, mut b) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    while left > 0 {
        let want = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
        let (got, had) = (
            fill(&mut one, &mut a[..want]).ok()?,
            fill(&mut two, &mut b[..want]).ok()?,
        );
        if got < want || had < want || a[..want] != b[..want] {
            return Some(false);
        }
        left -= want as u64;
    }
    Some(true)
}

fn begin_alike(shared: &Path, lane: &Path, stats: (FileStat, FileStat), upto: u64) -> bool {
    let lock = || kept().lock().unwrap_or_else(|e| e.into_inner());
    let key = (shared.to_path_buf(), lane.to_path_buf());
    let known = lock().get(&key).copied().filter(|known| {
        known.shared == stats.0
            && known.upto == upto
            && known.lane.same_file(&stats.1)
            && known.lane.len <= stats.1.len
    });
    let from = known.map_or(0, |known| known.upto.saturating_sub(LAST_WORDS));
    let alike = alike_between(shared, lane, from, upto) == Some(true);
    let mut kept = lock();
    if !alike {
        kept.remove(&key);
        return false;
    }
    if kept.len() >= MOST_KEPT && !kept.contains_key(&key) {
        kept.clear();
    }
    let now = Alike {
        shared: stats.0,
        lane: stats.1,
        upto,
    };
    kept.insert(key, now);
    true
}

pub fn standing(shared: &Path, lane: &Path) -> Option<Standing> {
    let there = stat_no_follow(lane).ok()?;
    let home = match stat_no_follow(shared) {
        Ok(home) => home,
        Err(StageError::Missing) => return Some(Standing::OnlyLane),
        Err(_) => return Some(Standing::Apart),
    };
    let upto = home.len.min(there.len);
    if !begin_alike(shared, lane, (home, there), upto) {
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
    let of_turn = turn_sessions.map(|sessions| sessions.join(place));
    if let Some(lane) = of_turn.filter(|lane| lane_is_read(&home, lane, true)) {
        return Some(lane);
    }
    let ahead = lanes()
        .map(|sessions| sessions.join(place))
        .filter(|lane| lane_is_read(&home, lane, false))
        .max_by_key(|lane| std::fs::metadata(lane).map_or(0, |meta| meta.len()));
    Some(ahead.unwrap_or(home))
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

pub fn newer<'a>(listed: &'a Path, told: &'a Path) -> &'a Path {
    if listed == told || !told.is_file() {
        return listed;
    }
    let place = |file: &'a Path| split(file).map(|(_, place)| place);
    let copies = || place(listed).is_some() && place(listed) == place(told);
    if !listed.is_file() || (copies() && lane_is_read(listed, told, false)) {
        told
    } else {
        listed
    }
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
