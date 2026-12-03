use serde_json::Value;
use std::path::Path;

const FILE: &str = ".notchling/gh-bot.json";
const MAX_BYTES: u64 = 4096;

pub fn app_id(root: &Path, repo: &str) -> Option<String> {
    let path = root.join(FILE);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    if let Some(named) = value.get("repo").and_then(Value::as_str) {
        if !named.eq_ignore_ascii_case(repo) {
            return None;
        }
    }
    let id = match value.get("appId")? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let ok = !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit());
    ok.then_some(id)
}

pub fn app_login(root: &Path) -> Option<String> {
    let path = root.join(FILE);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let login = value.get("login")?.as_str()?.trim();
    let ok = (1..=60).contains(&login.len())
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'[' | b']'));
    ok.then(|| login.to_string())
}

#[cfg(test)]
#[path = "bots_publish_config_tests.rs"]
mod tests;
