use crate::bots::write_fence;
use serde_json::Value;
use std::path::{Path, PathBuf};

const PATH_WORDS: [&str; 6] = ["path", "file", "target", "destination", "source", "dest"];

pub fn root_of(folder: &str) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_default()
}

pub fn request_paths(call: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |path: &str| {
        if !out.iter().any(|p| p == path) {
            out.push(path.to_string());
        }
    };
    if let Some(list) = call.get("locations").and_then(Value::as_array) {
        for path in list
            .iter()
            .filter_map(|l| l.get("path").and_then(Value::as_str))
        {
            add(path);
        }
    }
    if let Some(list) = call.get("content").and_then(Value::as_array) {
        for item in list
            .iter()
            .filter(|c| c.get("type").and_then(Value::as_str) == Some("diff"))
        {
            if let Some(path) = item.get("path").and_then(Value::as_str) {
                add(path);
            }
        }
    }
    if let Some(raw) = call.get("rawInput").and_then(Value::as_object) {
        for (key, value) in raw {
            let key = key.to_lowercase();
            if !PATH_WORDS.iter().any(|word| key.contains(word)) {
                continue;
            }
            if let Some(path) = value.as_str() {
                add(path);
            }
        }
    }
    out
}

pub fn allows(root: &Path, kind: &str, call: &Value) -> bool {
    let paths = request_paths(call);
    let needed = if kind == "move" { 2 } else { 1 };
    paths.len() >= needed
        && !root.as_os_str().is_empty()
        && paths
            .iter()
            .all(|path| write_fence::check(root, path).is_ok())
}

#[cfg(test)]
#[path = "agy_confine_tests.rs"]
mod tests;
