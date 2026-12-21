use super::metrics::Metrics;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const DOC: &str = notchling_engine::store_class::DELIVERY_METRICS_DOC;
pub const KEEP: usize = 52;
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigNote {
    pub state: String,
    pub hash: Option<String>,
    pub problem: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub project: String,
    pub week: String,
    pub days: u32,
    pub at: u64,
    pub branch: String,
    pub config: ConfigNote,
    pub complete: bool,
    pub metrics: Metrics,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    snapshots: Vec<Snapshot>,
}

fn parse(text: &str) -> Vec<Snapshot> {
    serde_json::from_str::<Doc>(text)
        .ok()
        .filter(|doc| doc.version == VERSION)
        .map(|doc| doc.snapshots)
        .unwrap_or_default()
}

fn same(a: &Snapshot, b: &Snapshot) -> bool {
    a.project == b.project && a.week == b.week && a.days == b.days
}

fn trim(list: &mut Vec<Snapshot>) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut keep: Vec<bool> = list
        .iter()
        .rev()
        .map(|s| {
            let n = seen.entry(s.project.clone()).or_default();
            *n += 1;
            *n <= KEEP
        })
        .collect();
    keep.reverse();
    let mut flags = keep.into_iter();
    list.retain(|_| flags.next().unwrap_or(true));
}

pub fn record(data_dir: &Path, snapshot: Snapshot) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |old| {
        let mut list = old.as_deref().map(parse).unwrap_or_default();
        match list.iter().position(|s| same(s, &snapshot)) {
            Some(i) => list[i] = snapshot,
            None => list.push(snapshot),
        }
        list.sort_by_key(|s| s.at);
        trim(&mut list);
        let doc = Doc {
            version: VERSION,
            snapshots: list,
        };
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .map(|_| ())
}

pub fn snapshots(data_dir: &Path, project: Option<&str>) -> Result<Vec<Snapshot>, String> {
    let text = store::doc(data_dir, DOC)?;
    let list = text.as_deref().map(parse).unwrap_or_default();
    Ok(list
        .into_iter()
        .filter(|s| project.is_none_or(|p| s.project == p))
        .collect())
}

pub fn projects(data_dir: &Path) -> Result<Vec<String>, String> {
    let names: BTreeSet<String> = snapshots(data_dir, None)?
        .into_iter()
        .map(|s| s.project)
        .collect();
    Ok(names.into_iter().collect())
}
