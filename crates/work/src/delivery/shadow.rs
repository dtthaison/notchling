use super::autonomy::{Condition, Conditions, TIERED_PHASE};
use super::config::Config;
use super::evidence::{judge, Blocker, Facts, Item};
use super::sources::Sources;
use super::tier::Tier;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DOC: &str = "daemon/delivery-shadow";
pub const KEEP: usize = 500;
pub const MIN_DAYS: u64 = 7;
pub const MIN_SETTLED: u64 = 10;
pub const DAY: u64 = 86_400;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Open,
    Merged,
    Closed,
}

impl End {
    pub fn key(self) -> &'static str {
        match self {
            End::Open => "open",
            End::Merged => "merged",
            End::Closed => "closed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub project: String,
    pub pull: u64,
    pub head: String,
    pub would_merge: bool,
    pub because: Vec<String>,
    pub first_seen: u64,
    pub seen: u64,
    pub end: End,
    pub ended_at: Option<u64>,
}

impl Entry {
    pub fn disagrees(&self) -> bool {
        match self.end {
            End::Open => false,
            End::Merged => !self.would_merge,
            End::Closed => self.would_merge,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub seen: u64,
    pub would_merge: u64,
    pub would_not: u64,
    pub merged: u64,
    pub closed: u64,
    pub open: u64,
    pub agree: u64,
    pub disagree: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub project: Option<String>,
    pub since: Option<u64>,
    pub days: u64,
    pub min_days: u64,
    pub min_settled: u64,
    pub compared: bool,
    pub counts: Counts,
    pub disagreements: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    entries: Vec<Entry>,
}

fn parse(text: Option<&str>) -> Vec<Entry> {
    text.and_then(|t| serde_json::from_str::<Doc>(t).ok())
        .filter(|doc| doc.version == VERSION)
        .map(|doc| doc.entries)
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Need {
    GatePinned,
    FloorT2,
    TestsT2,
    VerifiedIssue,
    ShadowCompared,
    BetaFirst,
    Caps,
}

impl Need {
    pub const ALL: [Need; 7] = [
        Need::GatePinned,
        Need::FloorT2,
        Need::TestsT2,
        Need::VerifiedIssue,
        Need::ShadowCompared,
        Need::BetaFirst,
        Need::Caps,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Need::GatePinned => Condition::GatePinned.key(),
            Need::FloorT2 => "floorT2AtFull",
            Need::TestsT2 => "testChangesT2",
            Need::VerifiedIssue => "verifiedIssue",
            Need::ShadowCompared => Condition::ShadowCompared.key(),
            Need::BetaFirst => "betaFirst",
            Need::Caps => "caps",
        }
    }

    pub fn title(self) -> &'static str {
        use notchling_locale::settings as words;
        match self {
            Need::GatePinned => Condition::GatePinned.title(),
            Need::FloorT2 => words::autonomy_need_floor_t2(),
            Need::TestsT2 => words::autonomy_need_tests_t2(),
            Need::VerifiedIssue => words::autonomy_need_verified_issue(),
            Need::ShadowCompared => Condition::ShadowCompared.title(),
            Need::BetaFirst => words::autonomy_need_beta_first(),
            Need::Caps => words::autonomy_need_caps(),
        }
    }
}

pub fn merge_missing(gate_pinned: bool, compared: bool, sources: &Sources) -> Vec<Need> {
    Need::ALL
        .into_iter()
        .filter(|need| match need {
            Need::GatePinned => !gate_pinned,
            Need::ShadowCompared => !compared,
            Need::FloorT2 => !sources.floor_t2,
            Need::TestsT2 => !sources.tests_t2,
            Need::VerifiedIssue => !sources.verified_issue,
            Need::BetaFirst => !sources.beta_first,
            Need::Caps => !sources.caps,
        })
        .collect()
}

pub fn key(project: &str) -> String {
    project.trim().to_ascii_lowercase()
}

pub fn would_merge(touches_floor: bool, facts: &Facts) -> (bool, Vec<String>) {
    let mut config = Config::defaults();
    config.phase = TIERED_PHASE;
    let met = Conditions {
        gate_pinned: true,
        merge_switch_on: true,
        shadow_compared: true,
    };
    let tier = if touches_floor { Tier::T2 } else { Tier::T1 };
    let verdict = judge(&config, &met, tier, facts);
    let mut because: Vec<String> = Vec::new();
    for blocker in &verdict.blockers {
        match blocker {
            Blocker::AlwaysPerson => because.push(blocker.title().to_string()),
            Blocker::Evidence => because.extend(verdict.missing.iter().map(|item| match item {
                Item::CiGreenOnMain => item.title().to_string(),
                _ => format!(
                    "{}: {}",
                    item.title(),
                    notchling_locale::settings::evidence_no_record()
                ),
            })),
            _ => {}
        }
    }
    (because.is_empty(), because)
}

fn save(entries: Vec<Entry>) -> Result<Option<String>, String> {
    let mut entries = entries;
    let extra = entries.len().saturating_sub(KEEP);
    entries.drain(..extra);
    serde_json::to_string(&Doc {
        version: VERSION,
        entries,
    })
    .map(Some)
    .map_err(|e| e.to_string())
}

pub fn observe(
    data_dir: &Path,
    project: &str,
    pull: u64,
    head: &str,
    would: bool,
    because: Vec<String>,
    now: u64,
) -> Result<(), String> {
    let name = key(project);
    store::update_doc(data_dir, DOC, |old| {
        let mut entries = parse(old.as_deref());
        match entries
            .iter_mut()
            .find(|e| e.project == name && e.pull == pull && e.end == End::Open)
        {
            Some(row) => {
                row.head = head.to_string();
                row.would_merge = would;
                row.because = because.clone();
                row.seen = now;
            }
            None => entries.push(Entry {
                project: name.clone(),
                pull,
                head: head.to_string(),
                would_merge: would,
                because: because.clone(),
                first_seen: now,
                seen: now,
                end: End::Open,
                ended_at: None,
            }),
        }
        save(entries)
    })
    .map(|_| ())
}

pub fn settle(data_dir: &Path, project: &str, pull: u64, end: End, now: u64) -> Result<(), String> {
    if end == End::Open {
        return Ok(());
    }
    let name = key(project);
    store::update_doc(data_dir, DOC, |old| {
        let mut entries = parse(old.as_deref());
        let mut changed = false;
        for row in entries
            .iter_mut()
            .filter(|e| e.project == name && e.pull == pull && e.end == End::Open)
        {
            row.end = end;
            row.ended_at = Some(now);
            changed = true;
        }
        if changed {
            save(entries)
        } else {
            Ok(old)
        }
    })
    .map(|_| ())
}

pub fn open_pulls(data_dir: &Path, project: &str) -> Result<Vec<u64>, String> {
    let name = key(project);
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())
        .into_iter()
        .filter(|e| e.project == name && e.end == End::Open)
        .map(|e| e.pull)
        .collect())
}

pub fn entries(data_dir: &Path, project: Option<&str>) -> Result<Vec<Entry>, String> {
    let wanted = project.map(key);
    let text = store::doc(data_dir, DOC)?;
    Ok(parse(text.as_deref())
        .into_iter()
        .filter(|e| wanted.as_deref().is_none_or(|p| e.project == p))
        .collect())
}

pub fn tally(rows: &[Entry]) -> Counts {
    let mut counts = Counts::default();
    for row in rows {
        counts.seen += 1;
        if row.would_merge {
            counts.would_merge += 1;
        } else {
            counts.would_not += 1;
        }
        match row.end {
            End::Open => counts.open += 1,
            End::Merged => counts.merged += 1,
            End::Closed => counts.closed += 1,
        }
        if row.end != End::Open {
            if row.disagrees() {
                counts.disagree += 1;
            } else {
                counts.agree += 1;
            }
        }
    }
    counts
}

pub fn report(data_dir: &Path, project: Option<&str>, now: u64) -> Result<Report, String> {
    let rows = entries(data_dir, project)?;
    let since = rows.iter().map(|e| e.first_seen).min();
    let days = since.map_or(0, |s| now.saturating_sub(s) / DAY);
    let counts = tally(&rows);
    Ok(Report {
        project: project.map(key),
        since,
        days,
        min_days: MIN_DAYS,
        min_settled: MIN_SETTLED,
        compared: days >= MIN_DAYS
            && counts.agree + counts.disagree >= MIN_SETTLED
            && counts.would_merge > 0,
        counts,
        disagreements: rows.into_iter().filter(Entry::disagrees).collect(),
    })
}
