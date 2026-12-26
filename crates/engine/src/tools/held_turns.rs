use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

pub const FILE: &str = "turns-running.json";

#[derive(Default, Deserialize)]
struct Saved {
    #[serde(default)]
    held: BTreeSet<String>,
}

pub fn read(data_dir: &Path) -> BTreeSet<String> {
    let saved = std::fs::read(data_dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_slice::<Saved>(&text).ok());
    saved.unwrap_or_default().held
}
