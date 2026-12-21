use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DOC: &str = "daemon/release-landed";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    landed: BTreeMap<String, String>,
}

fn key(project: &str) -> String {
    project.trim().to_ascii_lowercase()
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            landed: BTreeMap::new(),
        });
    };
    let doc: Doc = serde_json::from_str(text)
        .map_err(|e| format!("the kept landed batches can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!(
            "the kept landed batches are version {}, this Notchling reads {VERSION}",
            doc.version
        ));
    }
    Ok(doc)
}

fn write(doc: &Doc) -> Result<Option<String>, String> {
    if doc.landed.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(doc)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub fn mark(data_dir: &Path, project: &str, sha: &str) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        doc.landed.insert(key(project), sha.to_string());
        write(&doc)
    })
    .map(|_| ())
}

pub fn take(data_dir: &Path, project: &str) -> Result<Option<String>, String> {
    let mut taken = None;
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        taken = doc.landed.remove(&key(project));
        write(&doc)
    })?;
    Ok(taken)
}

pub fn pending(data_dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())?.landed)
}
