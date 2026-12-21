use super::shadow::DAY;
use super::train::history::{Event, Kind};
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DOC: &str = "daemon/delivery-reverts";
pub const KEEP: usize = 200;
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revert {
    pub project: String,
    pub sha: String,
    pub base: String,
    pub prs: Vec<u64>,
    pub at: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    version: u32,
    #[serde(default)]
    ready: Vec<Revert>,
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            ..Doc::default()
        });
    };
    let doc: Doc = serde_json::from_str(text).map_err(|e| format!("{DOC} can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!("{DOC} has version {}, not {VERSION}", doc.version));
    }
    Ok(doc)
}

pub fn arm(
    data_dir: &Path,
    project: &str,
    sha: &str,
    base: &str,
    prs: &[u64],
    at: u64,
) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        if doc
            .ready
            .iter()
            .any(|r| r.project == project && r.sha == sha)
        {
            return Ok(old);
        }
        doc.ready.push(Revert {
            project: project.to_string(),
            sha: sha.to_string(),
            base: base.to_string(),
            prs: prs.to_vec(),
            at,
        });
        let over = doc.ready.len().saturating_sub(KEEP);
        doc.ready.drain(..over);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })
    .map(|_| ())
}

pub fn ready(data_dir: &Path, project: &str) -> Result<Vec<Revert>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())?
        .ready
        .into_iter()
        .filter(|r| r.project == project)
        .collect())
}

pub fn armed(data_dir: &Path, project: &str, events: &[Event], now: u64) -> bool {
    let Ok(kept) = ready(data_dir, project) else {
        return false;
    };
    let since = now.saturating_sub(7 * DAY);
    events
        .iter()
        .filter(|e| e.kind == Kind::Landed && e.unattended && e.project == project && e.at > since)
        .all(|e| {
            e.sha
                .as_deref()
                .is_some_and(|sha| kept.iter().any(|r| r.sha == sha))
        })
}
