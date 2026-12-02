use super::rules::{Limits, BUILDER_CAP};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

pub const FILE: &str = "policy.json";
pub const MAX_FILE: u64 = 16 * 1024;
pub const LEVEL_LOG: &str = "log";
pub const LEVEL_BLOCK: &str = "block";

fn blocks(level: &str) -> Option<bool> {
    match level {
        LEVEL_LOG => Some(false),
        LEVEL_BLOCK => Some(true),
        _ => None,
    }
}

pub fn read(dir: &Path) -> Option<Limits> {
    let file = std::fs::File::open(dir.join(FILE)).ok()?;
    let mut text = String::new();
    file.take(MAX_FILE).read_to_string(&mut text).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let block = blocks(value.get("level")?.as_str()?)?;
    let cap = value
        .get("cap")
        .and_then(Value::as_u64)
        .filter(|n| (1..=64).contains(n))
        .unwrap_or(BUILDER_CAP);
    Some(Limits {
        cap,
        block,
        ..Limits::default()
    })
}

pub fn write(dir: &Path, cap: u64, level: &str) -> notchling_platform::Result<()> {
    if blocks(level).is_none() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "guard level").into());
    }
    std::fs::create_dir_all(dir)?;
    let text = json!({"v": 1, "level": level, "cap": cap}).to_string();
    notchling_platform::files::write_private_no_follow(&dir.join(FILE), text.as_bytes())
}

pub fn clear(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
}

pub fn sync(dir: &Path, level: Option<&str>, cap: u64) {
    if let Some(level) = level {
        let _ = write(dir, cap, level);
    } else {
        clear(dir);
    }
}
