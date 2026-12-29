use super::StoreLanes;
use notchling_engine::accounts::codex::store::lane::{
    clear_pending_session, read_record, real_sessions, settle_pending_starts, Settled, StartPlaces,
};
use notchling_engine::accounts::codex::store::lane_away::{
    away_in, recorded_sessions, AwayRollout,
};
use notchling_engine::tools::codex::turn_lane::TurnLanes;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const MOST_UNPINNED: usize = 512;

pub type Told = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct LaneHeld {
    turns: usize,
    holds: bool,
}

#[derive(Default)]
struct Held {
    seeded: bool,
    lanes: BTreeMap<PathBuf, LaneHeld>,
    starting: HashSet<String>,
    unpinned: HashSet<String>,
}

#[derive(Default)]
pub(super) struct Away {
    held: Mutex<Held>,
    changed: OnceLock<Told>,
    put_off: OnceLock<Told>,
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

    pub(super) fn turn_began(&self, home: &Path) {
        let mut held = self.held();
        let lane = held.lanes.entry(home.to_path_buf()).or_default();
        lane.turns += 1;
        lane.holds = true;
    }

    pub(super) fn turn_ended(&self, home: &Path) {
        if let Some(lane) = self.held().lanes.get_mut(home) {
            lane.turns = lane.turns.saturating_sub(1);
        }
        self.tell();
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
            held.lanes.entry(home).or_default().holds = true;
        }
    }

    pub fn away_folders(&self) -> Vec<PathBuf> {
        self.seed_away();
        let held = self.away.held();
        held.lanes
            .keys()
            .map(|home| home.join("sessions"))
            .collect()
    }

    pub fn away(&self) -> Vec<AwayRollout> {
        self.seed_away();
        let look: Vec<PathBuf> = {
            let held = self.away.held();
            let lanes = held.lanes.iter();
            lanes
                .filter(|(_, lane)| lane.holds)
                .map(|(home, _)| home.clone())
                .collect()
        };
        if look.is_empty() {
            return Vec::new();
        }
        let recorded = recorded_sessions(self.data_dir());
        let shared = self.store().shared_sessions_dir();
        let mut found = Vec::new();
        for home in look {
            let here = away_in(&home, &shared, &recorded);
            if here.is_empty() {
                if let Some(lane) = self.away.held().lanes.get_mut(&home) {
                    lane.holds = lane.turns > 0;
                }
            }
            found.extend(here);
        }
        found
    }
}
