use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Default)]
struct Open {
    held: HashMap<u64, Vec<String>>,
    before: HashMap<String, Vec<String>>,
}

impl Open {
    fn has(&self, path: &str) -> bool {
        self.held.values().flatten().any(|open| {
            open == path
                || self
                    .before
                    .get(open)
                    .is_some_and(|b| b.iter().any(|p| p == path))
        })
    }

    fn forget_closed(&mut self) {
        let held = &self.held;
        self.before
            .retain(|path, _| held.values().flatten().any(|open| open == path));
    }
}

fn all() -> MutexGuard<'static, Open> {
    static OPEN: OnceLock<Mutex<Open>> = OnceLock::new();
    let open = OPEN.get_or_init(Mutex::default);
    open.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Hold(u64);

impl Default for Hold {
    fn default() -> Hold {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Hold(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Hold {
    pub fn set(&self, paths: impl IntoIterator<Item = String>) {
        let mut open = all();
        open.held.insert(self.0, paths.into_iter().collect());
        open.forget_closed();
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut open = all();
        open.held.remove(&self.0);
        open.forget_closed();
    }
}

pub fn is_open(path: &str) -> bool {
    all().has(path)
}

pub(crate) fn joined_with(path: &str, before: &[String]) {
    let mut open = all();
    let held = open.held.values().flatten().any(|open| open == path);
    if held && !before.is_empty() {
        open.before.insert(path.to_string(), before.to_vec());
    } else {
        open.before.remove(path);
    }
}
