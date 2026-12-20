use super::autonomy::key;
use super::tier::Tier;
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DOC: &str = "daemon/earned-autonomy";
pub const KEEP: usize = 200;
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub tier: Tier,
    pub pull: Option<u64>,
    pub at: u64,
    pub by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub project: String,
    pub tier: Tier,
    pub action: String,
    pub pull: Option<u64>,
    pub by: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    projects: BTreeMap<String, Vec<Hold>>,
    log: Vec<Event>,
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            projects: BTreeMap::new(),
            log: Vec::new(),
        });
    };
    let doc: Doc = serde_json::from_str(text)
        .map_err(|e| format!("the kept earned autonomy can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!(
            "the kept earned autonomy is version {}, this Notchling reads {VERSION}",
            doc.version
        ));
    }
    Ok(doc)
}

pub fn needs_person(holds: &[Hold], tier: Tier) -> bool {
    tier == Tier::T2 || holds.iter().any(|h| h.tier == tier)
}

pub fn holds(data_dir: &Path, project: &str) -> Result<Vec<Hold>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())?
        .projects
        .remove(&key(project))
        .unwrap_or_default())
}

fn change(
    data_dir: &Path,
    project: &str,
    edit: impl FnOnce(&mut Vec<Hold>) -> Vec<(Tier, Option<u64>)>,
    action: &str,
    by: &str,
    at: u64,
) -> Result<Vec<Tier>, String> {
    let name = key(project);
    let mut touched: Vec<Tier> = Vec::new();
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        let list = doc.projects.entry(name.clone()).or_default();
        let done = edit(list);
        if list.is_empty() {
            doc.projects.remove(&name);
        }
        if done.is_empty() {
            return Ok(old);
        }
        for (tier, pull) in done {
            touched.push(tier);
            doc.log.push(Event {
                project: name.clone(),
                tier,
                action: action.to_string(),
                pull,
                by: by.to_string(),
                at,
            });
        }
        let extra = doc.log.len().saturating_sub(KEEP);
        doc.log.drain(..extra);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    Ok(touched)
}

pub fn record_revert(
    data_dir: &Path,
    project: &str,
    tier: Tier,
    pull: Option<u64>,
    by: &str,
    at: u64,
) -> Result<bool, String> {
    if tier == Tier::T2 {
        return Ok(false);
    }
    let hold = Hold {
        tier,
        pull,
        at,
        by: by.to_string(),
    };
    let made = change(
        data_dir,
        project,
        |list| {
            if list.iter().any(|h| h.tier == tier) {
                return Vec::new();
            }
            list.push(hold);
            list.sort_by_key(|h| h.tier);
            vec![(tier, pull)]
        },
        "revert",
        by,
        at,
    )?;
    Ok(!made.is_empty())
}

pub fn reset(
    data_dir: &Path,
    project: &str,
    tiers: &[Tier],
    by: &str,
    at: u64,
) -> Result<Vec<Tier>, String> {
    change(
        data_dir,
        project,
        |list| {
            let mut gone = Vec::new();
            list.retain(|h| {
                let drop = tiers.is_empty() || tiers.contains(&h.tier);
                if drop {
                    gone.push((h.tier, h.pull));
                }
                !drop
            });
            gone
        },
        "reset",
        by,
        at,
    )
}

pub fn history(data_dir: &Path, project: Option<&str>) -> Result<Vec<Event>, String> {
    let text = store::doc(data_dir, DOC)?;
    let wanted = project.map(key);
    let mut log = parse(text.as_deref())?.log;
    log.retain(|e| wanted.as_deref().is_none_or(|p| e.project == p));
    log.reverse();
    Ok(log)
}
