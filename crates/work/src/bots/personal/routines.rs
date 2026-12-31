use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::session::SessionPlan;
use crate::bots::model::{CatchUp, Overlap, Trigger, TriggerKind};
use crate::bots::trigger::{self, Decision, TriggerError};

pub const MINUTE_MS: i64 = 60_000;
pub const HOUR_MS: i64 = 60 * MINUTE_MS;
pub const DEFAULT_STALE_MS: i64 = 3 * HOUR_MS;
pub const MAX_STALE_MS: i64 = 24 * HOUR_MS;
pub const AWAKE_LEAD_MS: i64 = 2 * MINUTE_MS;
pub const RETRY_MAX_MS: i64 = 15 * MINUTE_MS;
pub const DEFAULT_TZ: &str = "UTC";
pub const ROUTINE_RECIPE: &str = "routine";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub id: String,
    pub cron: String,
    pub tz: String,
    pub prompt: Option<String>,
    pub skills: Vec<String>,
    pub skip: Vec<String>,
    pub stale_after_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineDecision {
    Idle,
    Busy { fire_at: i64 },
    Stale { fire_at: i64 },
    Fire { fire_at: i64, missed: u32 },
}

pub fn parse_stale(text: &str) -> Option<i64> {
    let t = text.trim();
    let unit_at = t.char_indices().last()?.0;
    let (digits, unit) = t.split_at(unit_at);
    let n: i64 = digits.parse().ok()?;
    let ms = match unit {
        "m" => n.checked_mul(MINUTE_MS)?,
        "h" => n.checked_mul(HOUR_MS)?,
        _ => return None,
    };
    (MINUTE_MS..=MAX_STALE_MS).contains(&ms).then_some(ms)
}

impl Routine {
    pub fn trigger(&self, bot: &str, on: bool, since: i64) -> Trigger {
        Trigger {
            id: self.id.clone(),
            bot: bot.to_string(),
            project: String::new(),
            kind: TriggerKind::Cron {
                expr: self.cron.clone(),
                tz: self.tz.clone(),
            },
            recipe: ROUTINE_RECIPE.to_string(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 0,
            on,
            since,
        }
    }

    pub fn validate(&self) -> Result<(), TriggerError> {
        trigger::validate_trigger(&self.trigger("bot", true, 0))
    }

    pub fn session_plan(&self) -> SessionPlan {
        SessionPlan::Fresh
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub on: bool,
    pub since: i64,
    pub last_fired: Option<i64>,
    pub running: bool,
}

pub fn prompt_of(r: &Routine) -> String {
    match &r.prompt {
        Some(p) if !p.trim().is_empty() => p.clone(),
        _ => r
            .skills
            .iter()
            .map(|s| format!("/{s}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub fn checked(r: &Routine) -> bool {
    r.skills.iter().any(|s| super::check_kit::checked_skill(s))
}

pub fn decide(r: &Routine, clock: Clock, now: i64) -> RoutineDecision {
    let t = r.trigger("bot", clock.on, clock.since);
    let (fire_at, missed, busy) = match trigger::due(&t, clock.last_fired, now, clock.running) {
        Decision::Idle => return RoutineDecision::Idle,
        Decision::Skipped { fire_at } => (fire_at, 0, true),
        Decision::Fire(d) => (d.fire_at, d.merged_missed, false),
    };
    if now - fire_at > r.stale_after_ms {
        return RoutineDecision::Stale { fire_at };
    }
    if busy {
        return RoutineDecision::Busy { fire_at };
    }
    RoutineDecision::Fire { fire_at, missed }
}

pub fn window(r: &Routine, clock: Clock, now: i64) -> Option<(i64, i64)> {
    if !clock.on {
        return None;
    }
    let pending = match decide(r, clock, now) {
        RoutineDecision::Fire { fire_at, .. } | RoutineDecision::Busy { fire_at } => Some(fire_at),
        _ => None,
    };
    let at = match pending {
        Some(at) => at,
        None => trigger::next_fire(&r.trigger("bot", true, clock.since), now)?,
    };
    Some((at - AWAKE_LEAD_MS, at + r.stale_after_ms))
}

pub fn wants_awake(routines: &[(Routine, Clock)], now: i64) -> bool {
    routines.iter().any(|(r, c)| {
        c.running || window(r, *c, now).is_some_and(|(start, end)| start <= now && now <= end)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fired {
    pub routine: String,
    pub fire_at: i64,
    pub at: i64,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

pub const OUTCOME_STARTED: &str = "started";
pub const OUTCOME_STALE: &str = "stale";
pub const OUTCOME_ENDED: &str = "ended";
pub const OUTCOME_TIMED_OUT: &str = "timed_out";
pub const OUTCOME_RETRY: &str = "retry";
pub const RUN_DEADLINE_MS: i64 = 10 * MINUTE_MS;
pub const RUN_ATTEMPTS: i64 = super::check_kit::MAX_RETRIES as i64 + 1;
pub const STALE_RUN_MS: i64 = RUN_DEADLINE_MS * RUN_ATTEMPTS + 5 * MINUTE_MS;

pub fn log_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("routines")
        .join(organization)
        .join(format!("{bot}.jsonl"))
}

pub fn on_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("routines")
        .join(organization)
        .join(format!("{bot}.on.json"))
}

pub fn read_on(path: &Path) -> Vec<String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn set_on(path: &Path, id: &str, on: bool) -> io::Result<Vec<String>> {
    let mut ids = read_on(path);
    ids.retain(|x| x != id);
    if on {
        ids.push(id.to_string());
        ids.sort();
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes =
        serde_json::to_vec(&ids).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    super::home::write_atomic(path, &bytes)?;
    Ok(ids)
}

pub fn read_log(path: &Path) -> Vec<Fired> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn append_log(path: &Path, row: &Fired) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line =
        serde_json::to_string(row).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

fn retried(rows: &[Fired], routine: &str, fire_at: i64) -> bool {
    rows.iter()
        .rev()
        .find(|f| f.routine == routine && f.fire_at == fire_at)
        .is_some_and(|f| f.outcome == OUTCOME_RETRY)
}

pub fn sent_back<'a>(rows: &'a [Fired], routine: &str, fire_at: i64) -> Vec<&'a Fired> {
    rows.iter()
        .filter(|f| f.routine == routine && f.fire_at == fire_at && f.outcome == OUTCOME_RETRY)
        .collect()
}

pub fn waiting(rows: &[Fired], routine: &str, fire_at: i64, now: i64) -> bool {
    let tries = sent_back(rows, routine, fire_at);
    let Some(last) = tries.last() else {
        return false;
    };
    let began = rows
        .iter()
        .rev()
        .find(|f| f.routine == routine && f.fire_at == fire_at && f.outcome == OUTCOME_STARTED)
        .map_or(last.at, |f| f.at);
    let wait = (MINUTE_MS << (tries.len() - 1).min(4)).min(RETRY_MAX_MS);
    let next = began.saturating_add(wait);
    now < next.max(last.until.unwrap_or(next))
}

pub fn unrun(rows: &[Fired], routine: &str) -> BTreeSet<i64> {
    rows.iter()
        .rev()
        .filter(|f| f.routine == routine)
        .take_while(|f| f.outcome != OUTCOME_ENDED)
        .filter(|f| f.outcome == OUTCOME_RETRY)
        .map(|f| f.fire_at)
        .collect()
}

pub fn last_fired(rows: &[Fired], routine: &str) -> Option<i64> {
    rows.iter()
        .filter(|f| f.routine == routine && !retried(rows, routine, f.fire_at))
        .map(|f| f.fire_at)
        .max()
}

pub fn running_since(rows: &[Fired], routine: &str) -> Option<(i64, i64)> {
    let last = last_fired(rows, routine)?;
    let mut since = None;
    for f in rows
        .iter()
        .filter(|f| f.routine == routine && f.fire_at == last)
    {
        match f.outcome.as_str() {
            OUTCOME_STARTED => since = Some(f.at),
            _ => since = None,
        }
    }
    since.map(|at| (last, at))
}

pub fn running(rows: &[Fired], routine: &str) -> bool {
    running_since(rows, routine).is_some()
}

pub fn overdue(rows: &[Fired], routine: &str, now: i64) -> Option<i64> {
    running_since(rows, routine)
        .filter(|(_, at)| now - at >= STALE_RUN_MS)
        .map(|(fire_at, _)| fire_at)
}
