use notchling_engine::forge::permission::Permission;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

const FILE: &str = "github-permissions.json";

pub const FILE_NAME: &str = FILE;

pub fn default_on(permission: Permission) -> bool {
    permission != Permission::Merge
}

fn read(dir: &Path) -> Result<Map<String, Value>, ()> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(map)) => Ok(map),
            _ => Err(()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(_) => Err(()),
    }
}

pub fn unreadable(dir: &Path) -> bool {
    read(dir).is_err()
}

pub fn merge_allowed(dir: &Path, project: &str) -> bool {
    match read(dir) {
        Ok(all) => match all.get(project) {
            Some(Value::Object(row)) => row.get("merge").and_then(Value::as_bool).unwrap_or(true),
            _ => true,
        },
        Err(()) => false,
    }
}

fn write(dir: &Path, all: Map<String, Value>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&Value::Object(all)).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(FILE), bytes).map_err(|e| e.to_string())
}

fn entry(row: &Map<String, Value>) -> BTreeMap<Permission, bool> {
    Permission::ALL
        .into_iter()
        .filter(|p| *p != Permission::Merge)
        .map(|p| {
            let on = row
                .get(p.key())
                .and_then(Value::as_bool)
                .unwrap_or_else(|| default_on(p));
            (p, on)
        })
        .collect()
}

pub fn load(dir: &Path, project: &str) -> BTreeMap<Permission, bool> {
    let Ok(mut all) = read(dir) else {
        return entry(&Map::new()).into_keys().map(|p| (p, false)).collect();
    };
    if let Some(Value::Object(row)) = all.get(project) {
        return entry(row);
    }
    let row = entry(&Map::new());
    let recorded: Map<String, Value> = row
        .iter()
        .map(|(p, on)| (p.key().to_string(), Value::Bool(*on)))
        .collect();
    all.insert(project.to_string(), Value::Object(recorded));
    let _ = write(dir, all);
    row
}

pub fn save(dir: &Path, project: &str, permission: Permission, on: bool) -> Result<(), String> {
    if permission == Permission::Merge {
        return Ok(());
    }
    let Ok(mut all) = read(dir) else {
        return Err(notchling_locale::delivery::permissions_file_unreadable(
            FILE,
        ));
    };
    let mut row = match all.remove(project) {
        Some(Value::Object(row)) => row,
        _ => {
            let mut fresh = Map::new();
            for (p, v) in entry(&Map::new()) {
                fresh.insert(p.key().to_string(), Value::Bool(v));
            }
            fresh
        }
    };
    row.insert(permission.key().to_string(), Value::Bool(on));
    all.insert(project.to_string(), Value::Object(row));
    write(dir, all)
}
