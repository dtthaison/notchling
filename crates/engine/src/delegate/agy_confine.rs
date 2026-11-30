use crate::bots::write_fence;
use serde_json::Value;
use std::path::{Path, PathBuf};

const PATH_KEYS: &[&str] = &[
    "path",
    "Path",
    "file_path",
    "filePath",
    "target_file",
    "TargetFile",
    "target_path",
    "destination",
    "dest",
    "source",
    "src",
    "AbsolutePath",
];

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
    for input in ["rawInput", "args"] {
        if let Some(value) = call.get(input) {
            input_paths(value, false, &mut add);
        }
    }
    out
}

fn input_paths(value: &Value, is_path: bool, add: &mut impl FnMut(&str)) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                input_paths(value, PATH_KEYS.contains(&key.as_str()), add);
            }
        }
        Value::Array(values) => {
            for value in values {
                input_paths(value, is_path, add);
            }
        }
        Value::String(path) if is_path => add(path),
        _ => {}
    }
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
