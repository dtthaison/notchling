use super::StoreLanes;
use notchling_engine::accounts::codex::store::lane::{
    clear_pending_session, read_record, real_sessions, settle_pending_starts, Settled, StartPlaces,
};
use notchling_engine::accounts::codex::store::lane_away::{
    away_in, files_in, left_in, recorded_sessions, AwayRollout, LaneFile,
};
use notchling_engine::tools::codex::copies::{home_of, rollout_now, Places};
use notchling_engine::tools::codex::turn_lane::TurnLanes;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const MOST_UNPINNED: usize = 512;

pub type Told = Arc<dyn Fn() + Send + Sync>;

struct Turn {
    home: PathBuf,
    session: Option<String>,
}

#[derive(Default)]
struct Held {
    seeded: bool,
    count: u64,
    lanes: BTreeMap<PathBuf, u64>,
    turns: HashMap<u64, Turn>,
    starting: HashSet<String>,
    unpinned: HashSet<String>,
}

impl Held {
    fn touch(&mut self, home: PathBuf) -> u64 {
        self.count += 1;
        self.lanes.insert(home, self.count);
        self.count
    }

    fn turn_here(&self, home: &Path, session: &str) -> bool {
        let mut turns = self.turns.values();
        turns.any(|turn| turn.home == home && turn.session.as_deref() == Some(session))
    }
}

#[derive(Default)]
pub(super) struct Away {
    held: Mutex<Held>,
    changed: OnceLock<Told>,
    put_off: OnceLock<Told>,
    #[cfg(test)]
    looks: std::sync::atomic::AtomicUsize,
}

impl Away {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self) {
        if let Some(changed) = self.changed.get() {
            changed();
        }
    }

    fn looked(&self) {
        #[cfg(test)]
        self.looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    pub(super) fn turn_began(&self, home: &Path) -> u64 {
        let mut held = self.held();
        let turn = held.touch(home.to_path_buf());
        let began = Turn {
            home: home.to_path_buf(),
            session: None,
        };
        held.turns.insert(turn, began);
        turn
    }

    pub(super) fn turn_writes(&self, turn: u64, session: &str) {
        if let Some(turn) = self.held().turns.get_mut(&turn) {
            turn.session = Some(session.to_owned());
        }
        self.tell();
    }

    pub(super) fn turn_ended(&self, turn: u64) {
        {
            let mut held = self.held();
            if let Some(ended) = held.turns.remove(&turn) {
                held.touch(ended.home);
            }
        }
        self.tell();
    }

    pub(super) fn turn_home(&self, session: &str) -> Option<PathBuf> {
        let held = self.held();
        let mut turns = held.turns.values();
        turns
            .find(|turn| turn.session.as_deref() == Some(session))
            .map(|turn| turn.home.clone())
    }

    pub(super) fn starting(&self, pending: &str) {
        self.held().starting.insert(pending.to_owned());
    }

    pub(super) fn settled(&self, pending: &str) {
        self.held().starting.remove(pending);
    }

    pub(super) fn unpinned(&self, session: &str) {
        let mut held = self.held();
        if held.unpinned.len() >= MOST_UNPINNED {
            held.unpinned.clear();
        }
        held.unpinned.insert(session.to_owned());
    }
}

pub(super) struct LeftHere {
    pub session: String,
    pub homes: Vec<PathBuf>,
}

impl StoreLanes {
    pub fn on_away_changed(&self, told: Told) {
        let _ = self.away.changed.set(told);
    }

    pub(super) fn on_put_off(&self, told: Told) {
        let _ = self.away.put_off.set(told);
    }

    pub(super) fn put_off(&self) {
        if let Some(told) = self.away.put_off.get() {
            told();
        }
    }

    pub(super) fn away_changed(&self) {
        self.away.tell();
    }

    pub(super) fn with_places<T>(&self, look: impl FnOnce(&StartPlaces) -> T) -> T {
        let (running, unpinned) = {
            let held = self.away.held();
            (held.starting.clone(), held.unpinned.clone())
        };
        look(&StartPlaces {
            data_dir: self.data_dir(),
            shared_sessions: &self.store().shared_sessions_dir(),
            lane_homes: &self.lane_homes(),
            running: &running,
            unpinned: &unpinned,
        })
    }

    pub(super) fn settle_starts(&self, ended: Option<&str>) -> Settled {
        let settled = self.with_places(|places| settle_pending_starts(places, ended));
        if !settled.recorded.is_empty() {
            self.away.held().seeded = false;
            self.away.tell();
        }
        settled
    }

    pub(super) fn session_deleted(&self, session: &str) {
        let _ = clear_pending_session(self.data_dir(), session);
        self.settle_starts(None);
    }

    pub(super) fn rollout_now(&self, session: &str) -> Option<PathBuf> {
        let turn_home = self.away.turn_home(session);
        let places = Places {
            shared_sessions: &self.store().shared_sessions_dir(),
            lane_homes: &self.lane_homes(),
            turn_home: turn_home.as_deref(),
        };
        rollout_now(&places, session)
    }

    pub fn came_home(&self, file: &str) -> Option<String> {
        let file = Path::new(file);
        if !file.starts_with(self.store().lane_root()) || file.is_file() {
            return None;
        }
        home_of(&self.store().shared_sessions_dir(), file)
            .map(|home| home.to_string_lossy().into_owned())
    }

    fn seed_away(&self) {
        if self.away.held().seeded {
            return;
        }
        let record = read_record(self.data_dir());
        let homes: Vec<PathBuf> = if record.sessions.is_empty() && record.broken.is_empty() {
            Vec::new()
        } else {
            let mut homes = self.lane_homes();
            homes.retain(|home| real_sessions(home).is_some());
            homes
        };
        let mut held = self.away.held();
        held.seeded = true;
        for home in homes {
            held.touch(home);
        }
    }

    pub fn away_folders(&self) -> Vec<PathBuf> {
        self.seed_away();
        let held = self.away.held();
        let homes = held.lanes.keys();
        homes.map(|home| home.join("sessions")).collect()
    }

    fn held_lanes(&self) -> Vec<(PathBuf, u64)> {
        self.seed_away();
        let held = self.away.held();
        held.lanes.iter().map(|(h, at)| (h.clone(), *at)).collect()
    }

    fn forget(&self, home: &Path, at: u64) {
        let mut held = self.away.held();
        let busy = held.turns.values().any(|turn| turn.home == home);
        if !busy && held.lanes.get(home) == Some(&at) {
            held.lanes.remove(home);
        }
    }

    #[cfg(test)]
    pub(super) fn lanes_walked(&self) -> usize {
        self.away.looks.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn files_of(&self, home: &Path, shared: &Path) -> Vec<LaneFile> {
        self.away.looked();
        files_in(home, shared)
    }

    pub fn away(&self) -> Vec<AwayRollout> {
        let lanes = self.held_lanes();
        if lanes.is_empty() {
            return Vec::new();
        }
        let recorded = recorded_sessions(self.data_dir());
        let shared = self.store().shared_sessions_dir();
        let mut found = Vec::new();
        for (home, at) in lanes {
            let turn_here = |session: &str| self.away.held().turn_here(&home, session);
            let files = self.files_of(&home, &shared);
            let here = away_in(&files, &recorded, turn_here);
            if here.is_empty() && left_in(&files, &recorded).is_empty() {
                self.forget(&home, at);
            }
            found.extend(here);
        }
        found
    }

    pub(super) fn left_here(&self) -> Vec<LeftHere> {
        let recorded = recorded_sessions(self.data_dir());
        let shared = self.store().shared_sessions_dir();
        let mut left: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for (home, at) in self.held_lanes() {
            let sessions = left_in(&self.files_of(&home, &shared), &recorded);
            if sessions.is_empty() {
                self.forget(&home, at);
            }
            for session in sessions {
                left.entry(session).or_default().push(home.clone());
            }
        }
        left.into_iter()
            .map(|(session, homes)| LeftHere { session, homes })
            .collect()
    }
}
