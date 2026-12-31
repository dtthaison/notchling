use super::manifest::Installation;
use super::needs::{granted, missing, Feature, Missing};
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub const DOC: &str = notchling_engine::store_class::GITHUB_INSTALLS_DOC;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub org: String,
    pub installation_id: u64,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_kind: Option<String>,
    pub all_repos: bool,
    #[serde(default)]
    pub permissions: Value,
    pub checked_ms: i64,
    #[serde(default)]
    pub suspended: bool,
    #[serde(default)]
    pub noticed: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    #[serde(default)]
    rows: Vec<Row>,
}

fn parse(text: Option<&str>) -> Doc {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

pub fn rows(data_dir: &Path, org: &str) -> Vec<Row> {
    let text = store::doc(data_dir, DOC).ok().flatten();
    parse(text.as_deref())
        .rows
        .into_iter()
        .filter(|r| r.org == org)
        .collect()
}

pub fn reads_granted(rows: &[Row], owner: &str, names: &[&'static str]) -> Vec<&'static str> {
    let ours: Vec<&Row> = rows
        .iter()
        .filter(|row| !row.suspended && row.account.eq_ignore_ascii_case(owner))
        .collect();
    names
        .iter()
        .copied()
        .filter(|name| {
            ours.iter()
                .any(|row| matches!(row.permissions[*name].as_str(), Some("read" | "write")))
        })
        .collect()
}

pub struct Refreshed {
    pub rows: Vec<Row>,
    pub new_missing: Vec<(u64, String, Missing)>,
}

pub fn missing_for(row: &Row, features: &[Feature]) -> Vec<Missing> {
    if row.suspended {
        return Vec::new();
    }
    missing(&granted(&row.permissions), features)
}

pub fn refresh(
    data_dir: &Path,
    org: &str,
    found: &[Installation],
    features: &[Feature],
    now_ms: i64,
) -> Result<Refreshed, String> {
    let mut out: Option<Refreshed> = None;
    store::update_doc(data_dir, DOC, |row| {
        let mut doc = parse(row.as_deref());
        let before: Vec<Row> = doc.rows.iter().filter(|r| r.org == org).cloned().collect();
        doc.rows.retain(|r| r.org != org);
        let mut fresh = Vec::new();
        let mut new_missing = Vec::new();
        for item in found {
            let old = before.iter().find(|r| r.installation_id == item.id);
            let mut next = Row {
                org: org.to_string(),
                installation_id: item.id,
                account: item.account.clone(),
                account_kind: item.account_kind.map(|k| k.name().to_string()),
                all_repos: item.all_repos,
                permissions: item.permissions.clone(),
                checked_ms: now_ms,
                suspended: item.suspended,
                noticed: Vec::new(),
            };
            let gaps = missing_for(&next, features);
            let mut keys: Vec<String> = Vec::new();
            for gap in gaps {
                let key = gap.key();
                if keys.contains(&key) {
                    continue;
                }
                let seen = old.is_some_and(|o| o.noticed.contains(&key));
                if !seen {
                    new_missing.push((item.id, item.account.clone(), gap));
                }
                keys.push(key);
            }
            next.noticed = keys;
            fresh.push(next);
        }
        doc.rows.extend(fresh.iter().cloned());
        out = Some(Refreshed {
            rows: fresh,
            new_missing,
        });
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    out.ok_or_else(|| "nothing was stored".into())
}

pub fn forget(data_dir: &Path, org: &str) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |row| {
        let mut doc = parse(row.as_deref());
        doc.rows.retain(|r| r.org != org);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .map(|_| ())
}

#[cfg(test)]
#[path = "tests_installs.rs"]
mod tests;
