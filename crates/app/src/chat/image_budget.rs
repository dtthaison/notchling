use std::collections::HashMap;
use std::hash::Hash;

pub const BYTES: u64 = 192 * 1024 * 1024;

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

    pub fn used(&mut self, key: &K, bytes: Option<u64>) -> Vec<K> {
        self.tick += 1;
        let tick = self.tick;
        let held = self.held.entry(key.clone()).or_insert(Held {
            used: tick,
            bytes: 0,
        });
        held.used = tick;
        if let Some(bytes) = bytes.filter(|b| *b != held.bytes) {
            self.bytes = self.bytes - held.bytes + bytes;
            held.bytes = bytes;
        }
        self.evict(key)
    }

    pub fn held(&self) -> (usize, u64) {
        (self.held.len(), self.bytes)
    }

    fn over(&self) -> bool {
        self.held.len() > 1 && (self.bytes > self.max_bytes || self.held.len() > self.max_count)
    }

    fn evict(&mut self, keep: &K) -> Vec<K> {
        let mut gone = Vec::new();
        while self.over() {
            let Some(oldest) = self
                .held
                .iter()
                .filter(|(k, _)| *k != keep)
                .min_by_key(|(_, h)| h.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(held) = self.held.remove(&oldest) {
                self.bytes -= held.bytes;
            }
            gone.push(oldest);
        }
        gone
    }
}
