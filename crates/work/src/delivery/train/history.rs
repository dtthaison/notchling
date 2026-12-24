use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DOC: &str = "daemon/delivery-train-log";
pub const KEEP: usize = 400;
pub const KEEP_READY: usize = 200;
pub const REASON_CHARS: usize = 300;
pub const DAY: u64 = 86_400;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Landed,
    Ejected,
    Held,
    Resumed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: u64,
    pub project: String,
    pub kind: Kind,
    pub prs: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waited: Vec<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lines: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unattended: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub days: u32,
    pub batches: u64,
    pub prs: u64,
    pub ejected: u64,
    pub held: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub last7: Window,
    pub last30: Window,
    pub median_wait_seconds: Option<u64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    version: u32,
    #[serde(default)]
    ready: BTreeMap<String, BTreeMap<u64, u64>>,
    #[serde(default)]
    events: Vec<Event>,
}

fn parse(text: Option<&str>) -> Doc {
    text.and_then(|t| serde_json::from_str::<Doc>(t).ok())
        .filter(|doc| doc.version == VERSION)
        .unwrap_or(Doc {
            version: VERSION,
            ..Doc::default()
        })
}

fn write(doc: &Doc) -> Result<Option<String>, String> {
    serde_json::to_string(doc)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn cut(text: &str) -> String {
    text.chars().take(REASON_CHARS).collect()
}

fn push(doc: &mut Doc, event: Event) {
    doc.events.push(event);
    let over = doc.events.len().saturating_sub(KEEP);
    if over > 0 {
        doc.events.drain(..over);
    }
}

fn forget(doc: &mut Doc, project: &str, prs: &[u64]) {
    if let Some(map) = doc.ready.get_mut(project) {
        for pr in prs {
            map.remove(pr);
        }
        if map.is_empty() {
            doc.ready.remove(project);
        }
    }
}

fn trim_ready(map: &mut BTreeMap<u64, u64>) {
    while map.len() > KEEP_READY {
        let oldest = map.iter().min_by_key(|(_, at)| **at).map(|(pr, _)| *pr);
        match oldest {
            Some(pr) => map.remove(&pr),
            None => break,
        };
    }
}

pub fn note_ready(data_dir: &Path, project: &str, pulls: &[(u64, u64)]) -> Result<(), String> {
    if pulls.is_empty() {
        return Ok(());
    }
    let seen = store::doc(data_dir, DOC)?;
    let doc = parse(seen.as_deref());
    let kept = doc.ready.get(project);
    if pulls
        .iter()
        .all(|(pr, at)| kept.and_then(|m| m.get(pr)) == Some(at))
    {
        return Ok(());
    }
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        let map = doc.ready.entry(project.to_string()).or_default();
        for (pr, at) in pulls {
            map.insert(*pr, *at);
        }
        trim_ready(map);
        write(&doc)
    })
    .map(|_| ())
}

pub fn landed(
    data_dir: &Path,
    project: &str,
    at: u64,
    prs: &[u64],
    sha: &str,
    lines: u64,
    unattended: bool,
) -> Result<Event, String> {
    let mut made: Option<Event> = None;
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        let known = doc.events.iter().rev().find(|e| {
            e.kind == Kind::Landed && e.project == project && e.sha.as_deref() == Some(sha)
        });
        if let Some(known) = known {
            made = Some(known.clone());
            return Ok(old);
        }
        let waited: Vec<u64> = prs
            .iter()
            .filter_map(|pr| doc.ready.get(project).and_then(|m| m.get(pr)))
            .map(|ready| at.saturating_sub(*ready))
            .collect();
        let event = Event {
            at,
            project: project.to_string(),
            kind: Kind::Landed,
            prs: prs.to_vec(),
            sha: Some(sha.to_string()),
            reason: None,
            waited,
            lines,
            unattended,
        };
        forget(&mut doc, project, prs);
        push(&mut doc, event.clone());
        made = Some(event);
        write(&doc)
    })?;
    made.ok_or_else(|| "nothing was kept".to_string())
}

pub fn ejected(
    data_dir: &Path,
    project: &str,
    at: u64,
    pr: u64,
    head: &str,
    reason: &str,
) -> Result<(), String> {
    note(
        data_dir,
        project,
        at,
        Kind::Ejected,
        vec![pr],
        Some(head),
        reason,
    )
}

pub fn held(
    data_dir: &Path,
    project: &str,
    at: u64,
    prs: Vec<u64>,
    reason: &str,
) -> Result<(), String> {
    note(data_dir, project, at, Kind::Held, prs, None, reason)
}

pub fn resumed(data_dir: &Path, project: &str, at: u64, prs: Vec<u64>) -> Result<(), String> {
    note(data_dir, project, at, Kind::Resumed, prs, None, "")
}

fn note(
    data_dir: &Path,
    project: &str,
    at: u64,
    kind: Kind,
    prs: Vec<u64>,
    head: Option<&str>,
    reason: &str,
) -> Result<(), String> {
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        if kind == Kind::Ejected {
            forget(&mut doc, project, &prs);
        }
        let reason = cut(reason.trim());
        push(
            &mut doc,
            Event {
                at,
                project: project.to_string(),
                kind,
                prs,
                sha: head.map(str::to_owned),
                reason: (!reason.is_empty()).then_some(reason),
                waited: Vec::new(),
                lines: 0,
                unattended: false,
            },
        );
        write(&doc)
    })
    .map(|_| ())
}

pub fn load(data_dir: &Path, project: Option<&str>) -> Result<Vec<Event>, String> {
    let text = store::doc(data_dir, DOC)?;
    let mut events = parse(text.as_deref()).events;
    if let Some(project) = project {
        events.retain(|e| e.project == project);
    }
    Ok(events)
}

fn window(events: &[Event], now: u64, days: u32) -> Window {
    let since = now.saturating_sub(u64::from(days) * DAY);
    let mut out = Window {
        days,
        batches: 0,
        prs: 0,
        ejected: 0,
        held: 0,
    };
    for event in events.iter().filter(|e| e.at >= since) {
        match event.kind {
            Kind::Landed => {
                out.batches += 1;
                out.prs += event.prs.len() as u64;
            }
            Kind::Ejected => out.ejected += event.prs.len().max(1) as u64,
            Kind::Held => out.held += 1,
            Kind::Resumed => {}
        }
    }
    out
}

fn median(mut values: Vec<u64>) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2
    })
}

pub fn summary(events: &[Event], now: u64) -> Summary {
    let since = now.saturating_sub(30 * DAY);
    let waits: Vec<u64> = events
        .iter()
        .filter(|e| e.kind == Kind::Landed && e.at >= since)
        .flat_map(|e| e.waited.iter().copied())
        .collect();
    Summary {
        last7: window(events, now, 7),
        last30: window(events, now, 30),
        median_wait_seconds: median(waits),
    }
}
