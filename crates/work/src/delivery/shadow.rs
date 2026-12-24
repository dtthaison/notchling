use super::autonomy::{Condition, Conditions, Level, FULL_PHASE, TIERED_PHASE};
use super::config::Config;
use super::evidence::{judge, review_gap, Blocker, Facts, Item};
use super::sources::Sources;
use super::tier::Tier;
use super::train::gates::{assess, GatePull, Policy, Reserved, Under};
use super::train::host::HostError;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const DOC: &str = "daemon/delivery-shadow";
pub const KEEP: usize = 500;
pub const MIN_DAYS: u64 = 7;
pub const MIN_SETTLED: u64 = 10;
pub const DAY: u64 = 86_400;
pub const KEPT_PASS_DAYS: usize = 60;
pub const JUDGE: u32 = 3;
const VERSION: u32 = 2;
const MADE_ONLY_BY_THE_TRAIN: [Item; 1] = [Item::SmokeOnM1];
const AS_IF_MERGE_WERE_ON: Conditions = Conditions {
    gate_pinned: true,
    merge_switch_on: true,
    shadow_compared: true,
};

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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Judged {
    pub would_merge: bool,
    pub waits: bool,
    pub because: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reviewed {
    pub reviewer: Option<String>,
    pub author: Option<String>,
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judgement {
    pub tier: Tier,
    pub review: Reviewed,
    pub pending: Vec<Item>,
    pub tiered: Judged,
    pub full: Judged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub project: String,
    pub pull: u64,
    pub head: String,
    pub would_merge: bool,
    pub because: Vec<String>,
    #[serde(default)]
    pub waits: bool,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub pending: Vec<Item>,
    #[serde(default)]
    pub full: Option<Judged>,
    #[serde(default)]
    pub review: Reviewed,
    pub first_seen: u64,
    pub seen: u64,
    pub end: End,
    pub ended_at: Option<u64>,
}

impl Entry {
    pub fn at(&self, level: Level) -> Option<Judged> {
        match level {
            Level::Full => self.full.clone(),
            Level::Ask | Level::Tiered => Some(Judged {
                would_merge: self.would_merge,
                waits: self.waits,
                because: self.because.clone(),
            }),
        }
    }

    pub fn disagrees(&self, level: Level) -> bool {
        let Some(judged) = self.at(level) else {
            return false;
        };
        match self.end {
            End::Open => false,
            End::Merged => !judged.would_merge && !judged.waits,
            End::Closed => judged.would_merge,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    pub compared: bool,
    pub counts: Counts,
    pub disagreements: Vec<Entry>,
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
    pub passes: u64,
    pub last_complete: Option<u64>,
    pub full: Compared,
}

impl Report {
    pub fn at(&self, level: Level) -> Compared {
        match level {
            Level::Full => self.full.clone(),
            Level::Ask | Level::Tiered => Compared {
                compared: self.compared,
                counts: self.counts.clone(),
                disagreements: self.disagreements.clone(),
            },
        }
    }

    pub fn compared_at(&self, level: Level) -> bool {
        match level {
            Level::Full => self.full.compared,
            Level::Ask | Level::Tiered => self.compared,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Passes {
    days: Vec<u64>,
    last: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Doc {
    version: u32,
    #[serde(default)]
    judge: u32,
    entries: Vec<Entry>,
    #[serde(default)]
    passes: BTreeMap<String, Passes>,
}

fn parse(text: Option<&str>) -> Doc {
    text.and_then(|t| serde_json::from_str::<Doc>(t).ok())
        .filter(|doc| doc.version == VERSION && doc.judge == JUDGE)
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

fn judged_at(level: Level, tier: Tier, always: bool, facts: &Facts) -> (Judged, Vec<Item>) {
    let mut config = Config::defaults();
    config.phase = if level == Level::Full {
        FULL_PHASE
    } else {
        TIERED_PHASE
    };
    let verdict = judge(&config, &AS_IF_MERGE_WERE_ON, tier, level, always, facts);
    let (pending, missing): (Vec<Item>, Vec<Item>) = verdict
        .missing
        .iter()
        .partition(|item| MADE_ONLY_BY_THE_TRAIN.contains(item));
    let mut because: Vec<String> = Vec::new();
    for blocker in &verdict.blockers {
        match blocker {
            Blocker::Evidence => because.extend(missing.iter().map(|item| match item {
                Item::CiGreenOnMain => item.title().to_string(),
                _ => format!(
                    "{}: {}",
                    item.title(),
                    notchling_locale::settings::evidence_no_record()
                ),
            })),
            other => because.push(other.title_at(level).to_string()),
        }
    }
    let judged = Judged {
        would_merge: because.is_empty(),
        waits: verdict.blockers.contains(&Blocker::AlwaysPerson),
        because,
    };
    (judged, pending)
}

pub fn would_merge(tier: Tier, always: bool, facts: &Facts) -> Judgement {
    let (tiered, pending) = judged_at(Level::Tiered, tier, always, facts);
    let (full, _) = judged_at(Level::Full, tier, always, facts);
    Judgement {
        tier,
        review: Reviewed {
            reviewer: facts.reviewer_model.clone(),
            author: facts.author_model.clone(),
            why: review_gap(facts).map(|gap| gap.title().to_string()),
        },
        pending,
        tiered,
        full,
    }
}

pub fn judge_pull(under: &Under, pull: &GatePull) -> Result<Judgement, HostError> {
    let policy = Policy {
        level: Level::Tiered,
        conditions: AS_IF_MERGE_WERE_ON,
    };
    let found = assess(under, &policy, pull, Reserved::default())?;
    Ok(would_merge(found.tier, found.always, &found.facts))
}

fn save(mut doc: Doc) -> Result<Option<String>, String> {
    let extra = doc.entries.len().saturating_sub(KEEP);
    doc.entries.drain(..extra);
    doc.version = VERSION;
    doc.judge = JUDGE;
    serde_json::to_string(&doc)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub fn observe(
    data_dir: &Path,
    project: &str,
    pull: u64,
    head: &str,
    judgement: &Judgement,
    now: u64,
) -> Result<(), String> {
    let name = key(project);
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        let found = doc
            .entries
            .iter()
            .position(|e| e.project == name && e.pull == pull && e.end == End::Open);
        let first_seen = found.map_or(now, |at| doc.entries[at].first_seen);
        let row = Entry {
            project: name.clone(),
            pull,
            head: head.to_string(),
            would_merge: judgement.tiered.would_merge,
            because: judgement.tiered.because.clone(),
            waits: judgement.tiered.waits,
            tier: Some(judgement.tier),
            pending: judgement.pending.clone(),
            full: Some(judgement.full.clone()),
            review: judgement.review.clone(),
            first_seen,
            seen: now,
            end: End::Open,
            ended_at: None,
        };
        match found {
            Some(at) => doc.entries[at] = row,
            None => doc.entries.push(row),
        }
        save(doc)
    })
    .map(|_| ())
}

pub fn passed(data_dir: &Path, project: &str, now: u64) -> Result<(), String> {
    let name = key(project);
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        let passes = doc.passes.entry(name.clone()).or_default();
        let day = now / DAY;
        if !passes.days.contains(&day) {
            passes.days.push(day);
        }
        let extra = passes.days.len().saturating_sub(KEPT_PASS_DAYS);
        passes.days.drain(..extra);
        passes.last = passes.last.max(now);
        save(doc)
    })
    .map(|_| ())
}

pub fn settle(
    data_dir: &Path,
    project: &str,
    pull: u64,
    head: &str,
    end: End,
    now: u64,
) -> Result<(), String> {
    if end == End::Open {
        return Ok(());
    }
    let name = key(project);
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref());
        let held = doc.entries.len();
        doc.entries.retain(|e| {
            e.project != name || e.pull != pull || e.end != End::Open || e.head == head
        });
        let mut changed = doc.entries.len() != held;
        for row in doc
            .entries
            .iter_mut()
            .filter(|e| e.project == name && e.pull == pull && e.end == End::Open)
        {
            row.end = end;
            row.ended_at = Some(now);
            changed = true;
        }
        if changed {
            save(doc)
        } else {
            Ok(old)
        }
    })
    .map(|_| ())
}

fn read(data_dir: &Path) -> Result<Doc, String> {
    Ok(parse(store::doc(data_dir, DOC)?.as_deref()))
}

pub fn open_pulls(data_dir: &Path, project: &str) -> Result<Vec<u64>, String> {
    let name = key(project);
    Ok(read(data_dir)?
        .entries
        .into_iter()
        .filter(|e| e.project == name && e.end == End::Open)
        .map(|e| e.pull)
        .collect())
}

pub fn entries(data_dir: &Path, project: Option<&str>) -> Result<Vec<Entry>, String> {
    let wanted = project.map(key);
    Ok(read(data_dir)?
        .entries
        .into_iter()
        .filter(|e| wanted.as_deref().is_none_or(|p| e.project == p))
        .collect())
}

pub fn tally(rows: &[Entry], level: Level) -> Counts {
    let mut counts = Counts::default();
    for row in rows {
        let Some(judged) = row.at(level) else {
            continue;
        };
        counts.seen += 1;
        if judged.would_merge {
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
            if row.disagrees(level) {
                counts.disagree += 1;
            } else {
                counts.agree += 1;
            }
        }
    }
    counts
}

fn compared(rows: &[Entry], level: Level, passes: u64) -> Compared {
    let counts = tally(rows, level);
    let ended_would_merge = rows
        .iter()
        .filter(|row| row.end != End::Open)
        .any(|row| row.at(level).is_some_and(|judged| judged.would_merge));
    Compared {
        compared: passes >= MIN_DAYS
            && counts.agree + counts.disagree >= MIN_SETTLED
            && ended_would_merge,
        counts,
        disagreements: rows
            .iter()
            .filter(|r| r.disagrees(level))
            .cloned()
            .collect(),
    }
}

pub fn report(data_dir: &Path, project: Option<&str>, now: u64) -> Result<Report, String> {
    let wanted = project.map(key);
    let doc = read(data_dir)?;
    let ours = |p: &str| wanted.as_deref().is_none_or(|w| w == p);
    let rows: Vec<Entry> = doc
        .entries
        .into_iter()
        .filter(|e| ours(&e.project))
        .collect();
    let kept: Vec<&Passes> = doc
        .passes
        .iter()
        .filter(|(p, _)| ours(p))
        .map(|(_, passes)| passes)
        .collect();
    let days_passed: BTreeSet<u64> = kept.iter().flat_map(|p| p.days.iter().copied()).collect();
    let passes = days_passed.len() as u64;
    let since = rows.iter().map(|e| e.first_seen).min();
    let days = since.map_or(0, |s| now.saturating_sub(s) / DAY);
    let tiered = compared(&rows, Level::Tiered, passes);
    Ok(Report {
        project: wanted.clone(),
        since,
        days,
        min_days: MIN_DAYS,
        min_settled: MIN_SETTLED,
        compared: tiered.compared,
        counts: tiered.counts,
        disagreements: tiered.disagreements,
        passes,
        last_complete: kept.iter().map(|p| p.last).max(),
        full: compared(&rows, Level::Full, passes),
    })
}
