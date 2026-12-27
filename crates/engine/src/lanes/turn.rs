use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub const TURN_WAIT: Duration = Duration::from_secs(3);

struct Held {
    turns: BTreeSet<PathBuf>,
    claims: BTreeMap<(PathBuf, String), Option<String>>,
}

static HELD: Mutex<Held> = Mutex::new(Held {
    turns: BTreeSet::new(),
    claims: BTreeMap::new(),
});
static FREED: Condvar = Condvar::new();

pub struct Turn(PathBuf);

#[must_use]
pub struct Claim((PathBuf, String));

fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn take_turn(lanes_file: &Path, wait: Duration) -> Option<Turn> {
    let (mut held, _) = FREED
        .wait_timeout_while(held(), wait, |held| held.turns.contains(lanes_file))
        .unwrap_or_else(|e| e.into_inner());
    held.turns
        .insert(lanes_file.to_path_buf())
        .then(|| Turn(lanes_file.to_path_buf()))
}

impl Turn {
    pub fn claim(&self, job: &str, lane: Option<&str>) -> Option<Claim> {
        let key = (self.0.clone(), job.to_string());
        let mut held = held();
        if held.claims.contains_key(&key) {
            return None;
        }
        held.claims.insert(key.clone(), lane.map(String::from));
        Some(Claim(key))
    }

    pub fn claimed(&self, job: &str) -> bool {
        self.any(|claimed, _| claimed == job)
    }

    pub fn claimed_in(&self, lane: &str) -> bool {
        self.any(|_, of| of == Some(lane))
    }

    fn any(&self, wanted: impl Fn(&str, Option<&str>) -> bool) -> bool {
        held()
            .claims
            .iter()
            .any(|((file, job), lane)| *file == self.0 && wanted(job, lane.as_deref()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        held().turns.remove(&self.0);
        FREED.notify_all();
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        held().claims.remove(&self.0);
    }
}

#[cfg(test)]
#[path = "turn_tests.rs"]
mod tests;
