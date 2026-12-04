use notchling_engine::bridge::net::crypto::sha256;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub struct Ledger {
    seen: Mutex<HashMap<PathBuf, [u8; 32]>>,
}

impl Ledger {
    pub fn record(&self, path: &Path, bytes: &[u8]) -> [u8; 32] {
        let hash = sha256(bytes);
        self.record_hash(path, hash);
        hash
    }

    pub(crate) fn record_hash(&self, path: &Path, hash: [u8; 32]) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.insert(path.to_path_buf(), hash);
        }
    }

    pub fn check(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        let known = self.seen.lock().ok().and_then(|s| s.get(path).copied());
        match known {
            None => Err(format!(
                "{} exists and hasn't been read in this session. Read it first.",
                path.display()
            )),
            Some(f) if f != sha256(bytes) => Err(format!(
                "{} changed since it was read. Read it again first.",
                path.display()
            )),
            Some(_) => Ok(()),
        }
    }
}
