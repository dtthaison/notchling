use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const FILE: &str = "agy-isolation.json";

#[derive(Default)]
struct Records {
    verified: Vec<String>,
    failed: Vec<String>,
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

pub fn key(program: &Path, version: &str) -> String {
    format!("{}@{}", program.display(), version)
}

fn list(root: &Value, name: &str) -> Vec<String> {
    root.get(name)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn read(data_dir: &Path) -> Records {
    std::fs::read(path(data_dir))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .map(|root| Records {
            verified: list(&root, "verified"),
            failed: list(&root, "failed"),
        })
        .unwrap_or_default()
}

fn write(data_dir: &Path, records: &Records) -> bool {
    let body = json!({"verified": records.verified, "failed": records.failed}).to_string();
    notchling_platform::files::write_private_no_follow(&path(data_dir), body.as_bytes()).is_ok()
}

pub fn is_verified(data_dir: &Path, key: &str) -> bool {
    let records = read(data_dir);
    records.verified.iter().any(|v| v == key) && !records.failed.iter().any(|v| v == key)
}

pub fn is_refused(data_dir: &Path, key: &str) -> bool {
    read(data_dir).failed.iter().any(|v| v == key)
}

pub fn record(data_dir: &Path, key: &str) -> bool {
    let mut records = read(data_dir);
    if !records.verified.iter().any(|v| v == key) {
        records.verified.push(key.to_string());
    }
    write(data_dir, &records)
}

pub fn record_failed(data_dir: &Path, key: &str) -> bool {
    let mut records = read(data_dir);
    records.verified.retain(|v| v != key);
    if !records.failed.iter().any(|v| v == key) {
        records.failed.push(key.to_string());
    }
    write(data_dir, &records)
}

#[cfg(test)]
#[path = "isolation_tests.rs"]
mod tests;
