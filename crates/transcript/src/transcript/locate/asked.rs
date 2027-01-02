use std::collections::HashMap;
use std::time::{Duration, Instant};

const TURN: Duration = Duration::from_secs(600);

pub(super) struct Asked<V> {
    lately: HashMap<String, V>,
    before: HashMap<String, V>,
    turned: Option<Instant>,
}

impl<V> Default for Asked<V> {
    fn default() -> Self {
        Asked {
            lately: HashMap::new(),
            before: HashMap::new(),
            turned: None,
        }
    }
}

impl<V> Asked<V> {
    pub fn get(&mut self, key: &str, now: Instant) -> Option<&V> {
        self.turn(now);
        if let Some((key, value)) = self.before.remove_entry(key) {
            self.lately.insert(key, value);
        }
        self.lately.get(key)
    }

    pub fn put(&mut self, key: String, value: V, now: Instant) {
        self.turn(now);
        self.before.remove(&key);
        self.lately.insert(key, value);
    }

    fn turn(&mut self, now: Instant) {
        let turned = *self.turned.get_or_insert(now);
        if now.saturating_duration_since(turned) >= TURN {
            self.before = std::mem::take(&mut self.lately);
            self.turned = Some(now);
        }
    }
}

#[cfg(test)]
#[path = "asked_tests.rs"]
mod tests;
