use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use rusqlite::Connection;

const OPEN_WAIT: Duration = Duration::from_secs(5);
const MOVE_WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Count {
    open: usize,
    moving: bool,
}

#[derive(Default)]
struct Gate {
    count: Mutex<Count>,
    changed: Condvar,
}

impl Gate {
    fn count(&self) -> MutexGuard<'_, Count> {
        self.count.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_until<'a>(
        &'a self,
        mut count: MutexGuard<'a, Count>,
        until: Instant,
        ready: impl Fn(&Count) -> bool,
    ) -> Option<MutexGuard<'a, Count>> {
        while !ready(&count) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            count = self
                .changed
                .wait_timeout(count, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        Some(count)
    }
}

fn key(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir)
        .or_else(|_| std::path::absolute(dir))
        .unwrap_or_else(|_| dir.to_path_buf())
}

fn gate(dir: &Path) -> Arc<Gate> {
    static GATES: OnceLock<Mutex<HashMap<PathBuf, Weak<Gate>>>> = OnceLock::new();
    let mut gates = GATES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    gates.retain(|_, held| held.strong_count() > 0);
    let key = key(dir);
    if let Some(found) = gates.get(&key).and_then(Weak::upgrade) {
        return found;
    }
    let made = Arc::new(Gate::default());
    gates.insert(key, Arc::downgrade(&made));
    made
}

#[cfg(any(test, feature = "testkit"))]
pub fn same_gate(a: &Path, b: &Path) -> bool {
    Arc::ptr_eq(&gate(a), &gate(b))
}

pub struct Opened(Arc<Gate>);

impl Drop for Opened {
    fn drop(&mut self) {
        let mut count = self.0.count();
        count.open = count.open.saturating_sub(1);
        drop(count);
        self.0.changed.notify_all();
    }
}

pub fn enter(dir: &Path) -> Result<Opened, String> {
    let gate = gate(dir);
    let count = gate.count();
    let Some(mut count) = gate.wait_until(count, Instant::now() + OPEN_WAIT, |c| !c.moving) else {
        return Err("cluster.db is being moved".to_string());
    };
    count.open += 1;
    drop(count);
    Ok(Opened(gate))
}

pub struct Moving(Arc<Gate>);

impl Drop for Moving {
    fn drop(&mut self) {
        self.0.count().moving = false;
        self.0.changed.notify_all();
    }
}

pub fn moving(dir: &Path) -> Result<Moving, String> {
    let gate = gate(dir);
    let until = Instant::now() + MOVE_WAIT;
    let count = gate.count();
    let Some(mut count) = gate.wait_until(count, until, |c| !c.moving) else {
        return Err("cluster.db is being moved".to_string());
    };
    count.moving = true;
    let idle = gate.wait_until(count, until, |c| c.open == 0).is_some();
    let held = Moving(gate);
    if idle {
        Ok(held)
    } else {
        Err("cluster.db is still in use".to_string())
    }
}

pub struct ClusterDb {
    db: Connection,
    _opened: Opened,
}

impl ClusterDb {
    pub(super) fn new(db: Connection, opened: Opened) -> ClusterDb {
        ClusterDb {
            db,
            _opened: opened,
        }
    }
}

impl Deref for ClusterDb {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.db
    }
}

impl DerefMut for ClusterDb {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.db
    }
}
