use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const FILE: &str = "agy-isolation.json";

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

fn versions(data_dir: &Path) -> Vec<String> {
    std::fs::read(path(data_dir))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|root| {
            root.get("verified").and_then(Value::as_array).map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default()
}

pub fn is_verified(data_dir: &Path, version: &str) -> bool {
    versions(data_dir).iter().any(|v| v == version)
}

pub fn record(data_dir: &Path, version: &str) -> bool {
    let mut all = versions(data_dir);
    if !all.iter().any(|v| v == version) {
        all.push(version.to_string());
    }
    let body = json!({"verified": all}).to_string();
    notchling_platform::files::write_private_no_follow(&path(data_dir), body.as_bytes()).is_ok()
}

#[cfg(test)]
#[path = "isolation_tests.rs"]
mod tests;
