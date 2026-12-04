use super::client::ToolDef;
use notchling_engine::bridge::net::files::write_private;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX: u64 = 8 * 1024 * 1024;

fn file(home: &Path, hash: &str) -> Option<PathBuf> {
    hash.bytes()
        .all(|c| c.is_ascii_hexdigit())
        .then(|| home.join("mcp-cache").join(format!("{hash}.json")))
}

pub fn read(home: &Path, hash: &str) -> Option<Vec<ToolDef>> {
    let path = file(home, hash)?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .ok()?
        .take(MAX)
        .read_to_end(&mut bytes)
        .ok()?;
    let doc: Value = serde_json::from_slice(&bytes).ok()?;
    doc.get("tools")?
        .as_array()?
        .iter()
        .map(ToolDef::from_cache)
        .collect()
}

pub fn write(home: &Path, hash: &str, tools: &[ToolDef]) {
    let Some(path) = file(home, hash) else {
        return;
    };
    let doc = json!({"tools": tools.iter().map(ToolDef::to_cache).collect::<Vec<_>>()});
    if let Ok(bytes) = serde_json::to_vec(&doc) {
        let _ = write_private(&path, &bytes);
    }
}

pub fn remove(home: &Path, hash: &str) {
    if let Some(path) = file(home, hash) {
        let _ = fs::remove_file(path);
    }
}
