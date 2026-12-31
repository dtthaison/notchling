use notchling_engine::limits::renew::{Claim, Claims};
use notchling_platform::files::write_private_no_follow;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

const RECORD: &str = "started.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub name: String,
    pub place: String,
    pub job: Option<String>,
    pub at_ms: i64,
}

pub struct LeftSessions {
    folder: PathBuf,
    writing: Mutex<()>,
    held: Claims,
}

impl LeftSessions {
    pub fn new(folder: PathBuf) -> LeftSessions {
        LeftSessions {
            folder,
            writing: Mutex::new(()),
            held: Claims::default(),
        }
    }

    pub fn hold(&self, name: &str) -> Option<Claim> {
        self.held.take(Some(name))
    }

    pub fn all(&self) -> Vec<Left> {
        std::fs::read_to_string(self.folder.join(RECORD))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn put(&self, left: &Left) {
        self.change(|all| {
            all.retain(|l| l.name != left.name);
            all.push(left.clone());
        });
    }

    pub fn forget(&self, name: &str) {
        self.change(|all| all.retain(|l| l.name != name));
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Left>)) {
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.all();
        change(&mut all);
        let Ok(text) = serde_json::to_vec(&all) else {
            return;
        };
        if std::fs::create_dir_all(&self.folder).is_ok() {
            let _ = write_private_no_follow(&self.folder.join(RECORD), &text);
        }
    }
}
