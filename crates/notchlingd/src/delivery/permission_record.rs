use notchling_engine::forge::permission::Permission;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

const FILE: &str = "github-permissions.json";

pub fn default_on(permission: Permission) -> bool {
    !matches!(permission, Permission::Merge | Permission::Release)
}

fn read(dir: &Path) -> Map<String, Value> {
    std::fs::read(dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

fn write(dir: &Path, all: Map<String, Value>) {
    if let Ok(bytes) = serde_json::to_vec_pretty(&Value::Object(all)) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(FILE), bytes);
    }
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
    let mut all = read(dir);
    if let Some(Value::Object(row)) = all.get(project) {
        return entry(row);
    }
    let row = entry(&Map::new());
    let recorded: Map<String, Value> = row
        .iter()
        .map(|(p, on)| (p.key().to_string(), Value::Bool(*on)))
        .collect();
    all.insert(project.to_string(), Value::Object(recorded));
    write(dir, all);
    row
}

pub fn save(dir: &Path, project: &str, permission: Permission, on: bool) {
    if permission == Permission::Merge {
        return;
    }
    let mut all = read(dir);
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
    write(dir, all);
}
