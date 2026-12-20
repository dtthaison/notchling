use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_SESSIONS: usize = 2000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    #[serde(default)]
    pub sessions: BTreeMap<String, bool>,
}

impl Choices {
    pub fn set(&mut self, session: &str, on: bool) {
        self.sessions.insert(session.to_string(), on);
        while self.sessions.len() > MAX_SESSIONS {
            let Some(first) = self
                .sessions
                .keys()
                .find(|k| k.as_str() != session)
                .cloned()
            else {
                break;
            };
            self.sessions.remove(&first);
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChromeStore {
    file: PathBuf,
    writing: Arc<Mutex<()>>,
}

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("codex-chrome.json")
}

impl ChromeStore {
    pub fn new(file: PathBuf) -> ChromeStore {
        ChromeStore {
            file,
            writing: Arc::new(Mutex::new(())),
        }
    }

    pub fn update(&self, change: impl FnOnce(&mut Choices)) -> bool {
        let _held = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let mut saved = self.load();
        change(&mut saved);
        self.save(&saved)
    }

    pub fn load(&self) -> Choices {
        std::fs::read(&self.file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, choices: &Choices) -> bool {
        let Ok(bytes) = serde_json::to_vec(choices) else {
            return false;
        };
        if let Some(dir) = self.file.parent() {
            if ensure_private_dir(dir).is_err() {
                return false;
            }
        }
        write_private_no_follow(&self.file, &bytes).is_ok()
    }
}

#[cfg(test)]
#[path = "chrome_store_tests.rs"]
mod tests;
