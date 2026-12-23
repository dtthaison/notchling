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
    frame_start: u64,
    floor: Option<u64>,
}

impl<K: Clone + Eq + Hash> Budget<K> {
    pub fn new(max_bytes: u64, max_count: usize) -> Budget<K> {
        Budget {
            held: HashMap::new(),
            tick: 0,
            bytes: 0,
            max_bytes,
            max_count: max_count.max(1),
            frame_start: 1,
            floor: None,
        }
    }

    pub fn used(&mut self, key: &K, bytes: Option<u64>) -> Vec<K> {
        self.touch(key);
        let held = self.held.get_mut(key);
        if let (Some(held), Some(bytes)) = (held, bytes) {
            self.bytes = self.bytes - held.bytes + bytes;
            held.bytes = bytes;
        }
        self.evict(key)
    }

    pub fn touch(&mut self, key: &K) {
        self.tick += 1;
        let tick = self.tick;
        self.held
            .entry(key.clone())
            .or_insert(Held {
                used: tick,
                bytes: 0,
            })
            .used = tick;
    }

    pub fn frame(&mut self) {
        self.floor = Some(self.frame_start);
        self.frame_start = self.tick + 1;
    }

    pub fn recent(&self, key: &K) -> bool {
        let used = self.held.get(key).map(|held| held.used);
        used.zip(self.floor)
            .is_some_and(|(used, floor)| used >= floor)
    }

    pub fn forget(&mut self, key: &K) {
        if let Some(held) = self.held.remove(key) {
            self.bytes -= held.bytes;
        }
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
                .filter(|(k, _)| *k != keep && !self.recent(k))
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
