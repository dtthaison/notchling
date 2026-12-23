use std::collections::HashMap;
use std::hash::Hash;

pub const BYTES: u64 = 48 * 1024 * 1024;

pub const COUNT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    used: u64,
    bytes: u64,
}

#[derive(Debug)]
pub struct Budget<K> {
    held: HashMap<K, Held>,
    tick: u64,
    bytes: u64,
    max_bytes: u64,
    max_count: usize,
}

impl<K: Clone + Eq + Hash> Budget<K> {
    pub fn new(max_bytes: u64, max_count: usize) -> Budget<K> {
        Budget {
            held: HashMap::new(),
            tick: 0,
            bytes: 0,
            max_bytes,
            max_count: max_count.max(1),
        }
    }

    pub fn finished(&mut self, key: &K, bytes: u64) {
        self.tick += 1;
        let used = self.tick;
        if let Some(old) = self.held.insert(key.clone(), Held { used, bytes }) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
    }

    pub fn touch(&mut self, key: &K) {
        self.tick += 1;
        if let Some(held) = self.held.get_mut(key) {
            held.used = self.tick;
        }
    }

    pub fn mark(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    pub fn held(&self) -> (usize, u64) {
        (self.held.len(), self.bytes)
    }

    pub fn over(&self) -> bool {
        self.held.len() > 1 && (self.bytes > self.max_bytes || self.held.len() > self.max_count)
    }

    pub fn sweep(&mut self, mark: u64, replaced: &[K]) -> Vec<K> {
        let mut gone = Vec::new();
        for key in replaced {
            if self.held.get(key).is_some_and(|held| held.used <= mark) {
                self.forget(key);
                gone.push(key.clone());
            }
        }
        while self.over() {
            let Some(oldest) = self
                .held
                .iter()
                .filter(|(_, held)| held.used <= mark)
                .min_by_key(|(_, held)| held.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.forget(&oldest);
            gone.push(oldest);
        }
        gone
    }

    fn forget(&mut self, key: &K) {
        if let Some(held) = self.held.remove(key) {
            self.bytes -= held.bytes;
        }
    }
}
