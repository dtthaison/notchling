use notchling_engine::bridge::net::files::{lock_path, write_private, FileLock};
use serde_json::{json, Map, Value};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct Approvals {
    path: PathBuf,
}

impl Approvals {
    pub fn at(home: &Path) -> Approvals {
        Approvals {
            path: home.join("mcp-approved.json"),
        }
    }

    fn read(&self) -> Result<Map<String, Value>, String> {
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if !meta.is_file() => {
                return Err(format!("{} isn't a regular file.", self.path.display()))
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Map::new()),
            Err(e) => return Err(format!("Couldn't read {}: {e}", self.path.display())),
        }
        let bytes = fs::read(&self.path)
            .map_err(|e| format!("Couldn't read {}: {e}", self.path.display()))?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(map)) => Ok(map),
            _ => Err(format!("{} isn't valid.", self.path.display())),
        }
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.read()
            .ok()
            .and_then(|doc| doc.get("servers").and_then(Value::as_object).cloned())
            .is_some_and(|servers| servers.contains_key(hash))
    }

    pub fn add(&self, hash: &str, name: &str, now: u64) -> Result<(), String> {
        self.change(|servers| {
            servers.insert(hash.to_string(), json!({"name": name, "approved": now}));
        })
    }

    pub fn remove(&self, hash: &str) -> Result<(), String> {
        if !self.path.exists() {
            return Ok(());
        }
        self.change(|servers| {
            servers.remove(hash);
        })
    }

    fn change(&self, edit: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
        let work = || -> Result<(), Box<dyn std::error::Error>> {
            if let Ok(meta) = fs::symlink_metadata(lock_path(&self.path)) {
                if !meta.is_file() {
                    return Err("the lock file isn't a regular file".into());
                }
            }
            let _lock = FileLock::acquire(&self.path)?;
            let mut doc = self.read()?;
            let servers = doc
                .entry("servers")
                .or_insert_with(|| Value::Object(Map::new()));
            let Some(servers) = servers.as_object_mut() else {
                return Err("the approvals file is malformed".into());
            };
            edit(servers);
            write_private(&self.path, &serde_json::to_vec_pretty(&Value::Object(doc))?)?;
            Ok(())
        };
        work().map_err(|e| format!("Couldn't save the MCP approval: {e}"))
    }
}
