use crate::bots::write_fence;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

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

pub const SANDBOX_TARGET: &str = "/tmp/nl-target-delegate";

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

pub fn within(root: &Path, call: &Value) -> bool {
    let paths = request_paths(call);
    !paths.is_empty() && !root.as_os_str().is_empty() && paths.iter().all(|path| inside(root, path))
}

fn inside(root: &Path, raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    let given = Path::new(raw);
    let full = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    if full.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    let mut existing = full.as_path();
    let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
    let resolved = loop {
        if let Ok(real) = std::fs::canonicalize(existing) {
            break real;
        }
        let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
            return false;
        };
        rest.push(name);
        existing = parent;
    };
    let mut path = resolved;
    path.extend(rest.iter().rev());
    path.strip_prefix(root)
        .is_ok_and(|inner| inner.components().all(|c| c.as_os_str() != ".git"))
}

pub fn sandbox_env(
    path: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
    target: Option<&std::ffi::OsStr>,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let Some(home) = home {
        let cargo = home.join(".cargo/bin");
        let mut dirs: Vec<PathBuf> = path
            .map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default();
        if !dirs.contains(&cargo) {
            dirs.insert(0, cargo);
        }
        if let Ok(joined) = std::env::join_paths(dirs) {
            env.push(("PATH".to_string(), joined.to_string_lossy().into_owned()));
        }
    }
    let target = target
        .map(Path::new)
        .filter(|t| t.starts_with("/tmp") || t.starts_with("/private/tmp"))
        .map_or_else(
            || SANDBOX_TARGET.to_string(),
            |t| t.to_string_lossy().into_owned(),
        );
    env.push(("CARGO_TARGET_DIR".to_string(), target));
    env
}

pub const GITCONFIG: &str = ".gitconfig";

pub fn real_home_env(
    real_home: Option<&Path>,
    scoped_home: &Path,
    set: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let mut env: Vec<(String, String)> = Vec::new();
    if let Some(home) = real_home {
        for (key, rest) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
            if !set(key) {
                env.push((key.to_string(), text(home.join(rest))));
            }
        }
    }
    env.push((
        "GIT_CONFIG_GLOBAL".to_string(),
        text(scoped_home.join(GITCONFIG)),
    ));
    env.push((
        "GH_CONFIG_DIR".to_string(),
        text(scoped_home.join(".config/gh")),
    ));
    env
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
}

fn quote(value: &str) -> String {
    let clean: String = value.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn minimal_gitconfig(texts: &[String]) -> String {
    let mut name: Option<String> = None;
    let mut email: Option<String> = None;
    for text in texts {
        let mut in_user = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_user = line.eq_ignore_ascii_case("[user]");
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|_| in_user) else {
                continue;
            };
            let slot = match key.trim().to_ascii_lowercase().as_str() {
                "name" => &mut name,
                "email" => &mut email,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(unquote(value));
            }
        }
    }
    let mut out = String::from("[user]\n");
    if let Some(name) = name {
        out.push_str(&format!("\tname = {}\n", quote(&name)));
    }
    if let Some(email) = email {
        out.push_str(&format!("\temail = {}\n", quote(&email)));
    }
    out
}

#[cfg(test)]
#[path = "agy_confine_tests.rs"]
mod tests;
