use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub const TURN_WAIT: Duration = Duration::from_secs(3);

static TAKEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static FREED: Condvar = Condvar::new();

pub struct Turn(PathBuf);

fn taken() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    TAKEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn take_turn(lanes_file: &Path, wait: Duration) -> Option<Turn> {
    let (mut taken, _) = FREED
        .wait_timeout_while(taken(), wait, |taken| taken.contains(lanes_file))
        .unwrap_or_else(|e| e.into_inner());
    taken
        .insert(lanes_file.to_path_buf())
        .then(|| Turn(lanes_file.to_path_buf()))
}

impl Drop for Turn {
    fn drop(&mut self) {
        taken().remove(&self.0);
        FREED.notify_all();
    }
}

#[cfg(test)]
#[path = "turn_tests.rs"]
mod tests;
