use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub struct Ledger {
    seen: Mutex<HashMap<PathBuf, u64>>,
}

pub fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

impl Ledger {
    pub fn record(&self, path: &Path, bytes: &[u8]) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.insert(path.to_path_buf(), fingerprint(bytes));
        }
    }

    pub fn check(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let known = self.seen.lock().ok().and_then(|s| s.get(path).copied());
        match known {
            None => Err(format!(
                "{} exists and hasn't been read in this session. Read it first.",
                path.display()
            )),
            Some(f) if f != fingerprint(bytes) => Err(format!(
                "{} changed since it was read. Read it again first.",
                path.display()
            )),
            Some(_) => Ok(()),
        }
    }
}
