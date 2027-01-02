use std::collections::HashMap;

use notchling_engine::bots::policy::Policy;
use notchling_kit::Ink;
use notchling_locale as t;
use serde_json::Value;

use super::reviews::{reviews_of, Reviews};
use super::schedule::{rows_of, ScheduleRow};
use super::verdicts::{verdicts_of, Verdicts};

pub const QUIET_MS: i64 = 24 * 60 * 60 * 1000;
pub const POLL_MS: u64 = 4_000;
pub const RUNS_SHOWN: usize = 5;
pub const BUILDER: &str = "builder";
const FAR_MS: i64 = 365 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub on: bool,
    pub bots: Value,
    pub triggers: HashMap<(String, String), Value>,
    pub builders: Vec<(String, Value)>,
    pub runs: Vec<(String, Value)>,
    pub items: Vec<(String, Value)>,
    pub details: Vec<(String, Value)>,
    pub reviews: Vec<(String, Value)>,
    pub verdicts: Vec<(String, Value)>,
    pub work: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRow {
    pub bot: String,
    pub level: String,
    pub can_run: bool,
    pub paused: bool,
    pub ends_ms: Option<i64>,
    pub checks_run: Option<String>,
    pub(super) schedule: Option<Vec<ScheduleRow>>,
}

impl BotRow {
    pub fn standing(&self) -> String {
        if self.can_run {
            level_word(&self.level)
        } else {
            t::bots::board_level_cannot_run().to_owned()
        }
    }

    pub fn works(&self) -> bool {
        self.can_run && !self.paused && self.level != "off"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRow {
    pub outcome: Option<String>,
    pub started_ms: i64,
    pub machine: String,
    pub tool: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParkedRow {
    pub id: String,
    pub title: String,
    pub resets_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub organization: Option<String>,
    pub has_repository: Option<bool>,
    pub issue_policy: Policy,
    pub paused: bool,
    pub bots: Vec<BotRow>,
    pub runs: Vec<RunRow>,
    pub parked: Vec<ParkedRow>,
    pub waiting: usize,
    pub reviews: Reviews,
    pub verdicts: Verdicts,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub on: bool,
    pub active: Vec<ProjectCard>,
    pub quiet: Vec<ProjectCard>,
}

impl ProjectCard {
    pub fn repository_notice(&self) -> Option<&'static str> {
        (self.has_repository == Some(false)).then(t::bots::board_no_repo)
    }
}

impl Board {
    pub fn is_empty(&self) -> bool {
        self.active.is_empty() && self.quiet.is_empty()
    }

    pub fn from_raw(raw: &Raw, now_ms: i64) -> Board {
        let mut cards = cards_of(raw, now_ms);
        cards.sort_by(|a, b| a.name.cmp(&b.name));
        let (quiet, active): (Vec<_>, Vec<_>) =
            cards.into_iter().partition(|c| is_quiet(c, now_ms));
        Board {
            on: raw.on,
            active,
            quiet,
        }
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn named<'a>(pairs: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    pairs.iter().find(|(p, _)| p == name).map(|(_, v)| v)
}

fn cards_of(raw: &Raw, now_ms: i64) -> Vec<ProjectCard> {
    let mut names: Vec<String> = Vec::new();
    for bot in list(&raw.bots, "bots") {
        if let Some(project) = text(bot, "project") {
            if !names.contains(&project) {
                names.push(project);
            }
        }
    }
    names
        .into_iter()
        .map(|name| card_of(raw, name, now_ms))
        .collect()
}

fn checks_run_line(builder: &Value) -> Option<String> {
    let run = &builder["checksRun"];
    let missing: Vec<&str> = run["missing"]
        .as_array()
        .map(|all| all.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    match run["at"].as_str()? {
        "machine" => Some(t::bots::checks_run_machine().to_string()),
        "this_mac" => Some(t::bots::checks_run_here().to_string()),
        "none" if missing.is_empty() => Some(t::bots::checks_no_machine().to_string()),
        "none" => Some(t::bots::checks_here_lacks(&missing.join(", "))),
        _ => None,
    }
}

fn card_of(raw: &Raw, name: String, now_ms: i64) -> ProjectCard {
    let mine = |b: &&Value| text(b, "project").as_deref() == Some(name.as_str());
    let bots: Vec<BotRow> = list(&raw.bots, "bots")
        .filter(mine)
        .filter_map(|b| {
            let bot = text(b, "bot")?;
            let schedule = raw
                .triggers
                .get(&(name.clone(), bot.clone()))
                .map(|reply| rows_of(reply, now_ms));
            let checks_run = named(&raw.builders, &name)
                .filter(|_| bot == BUILDER)
                .and_then(checks_run_line);
            Some(BotRow {
                bot,
                checks_run,
                level: text(b, "level").unwrap_or_default(),
                can_run: b.get("canRun").and_then(Value::as_bool) != Some(false),
                paused: b.get("paused").and_then(Value::as_bool) == Some(true),
                ends_ms: b.get("grantEnds").and_then(Value::as_i64),
                schedule,
            })
        })
        .collect();
    let organization = list(&raw.bots, "bots")
        .find(mine)
        .and_then(|b| text(b, "organization"));
    let has_repository = list(&raw.bots, "bots")
        .filter(mine)
        .find_map(|b| b.get("hasRepository").and_then(Value::as_bool));
    let issue_policy = list(&raw.bots, "bots")
        .filter(mine)
        .find_map(|b| b.get("issuePolicy").and_then(Value::as_str))
        .and_then(Policy::parse)
        .unwrap_or_default();
    let paused = !bots.is_empty() && bots.iter().all(|b| b.paused);
    let runs = named(&raw.runs, &name).map(runs_of).unwrap_or_default();
    let items: Vec<&Value> = named(&raw.items, &name)
        .map(|v| list(v, "items").collect())
        .unwrap_or_default();
    let waiting = items
        .iter()
        .filter(|i| {
            text(i, "state").is_some_and(|s| s == "proposed" || s.starts_with("waiting_for_you"))
        })
        .count();
    let parked = items
        .iter()
        .filter(|i| text(i, "state").is_some_and(|s| s.starts_with("parked")))
        .filter_map(|i| {
            let id = text(i, "id")?;
            Some(ParkedRow {
                title: text(i, "title").unwrap_or_default(),
                resets_ms: named(&raw.details, &id).and_then(reset_of),
                id,
            })
        })
        .collect();
    let reviews = named(&raw.reviews, &name)
        .map(reviews_of)
        .unwrap_or_default();
    let verdicts = named(&raw.verdicts, &name)
        .map(verdicts_of)
        .unwrap_or_default();
    ProjectCard {
        name,
        organization,
        has_repository,
        issue_policy,
        paused,
        bots,
        runs,
        parked,
        waiting,
        reviews,
        verdicts,
    }
}

pub fn runs_of(reply: &Value) -> Vec<RunRow> {
    let mut runs: Vec<RunRow> = list(reply, "runs")
        .filter_map(|r| {
            Some(RunRow {
                outcome: text(r, "outcome"),
                started_ms: r.get("startedMs").and_then(Value::as_i64)?,
                machine: text(r, "machine").unwrap_or_default(),
                tool: text(r, "tool").unwrap_or_default(),
                note: text(r, "note"),
            })
        })
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.started_ms));
    runs.truncate(RUNS_SHOWN);
    runs
}

pub fn parked_ids(items: &Value) -> Vec<String> {
    list(items, "items")
        .filter(|i| text(i, "state").is_some_and(|s| s.starts_with("parked")))
        .filter_map(|i| text(i, "id"))
        .collect()
}

pub fn reset_of(detail: &Value) -> Option<i64> {
    let latest = list(detail, "events")
        .filter(|e| text(e, "to").is_some_and(|to| to.starts_with("parked")))
        .max_by_key(|e| e.get("atMs").and_then(Value::as_i64).unwrap_or(0))?;
    let at = latest.get("atMs").and_then(Value::as_i64)?;
    latest
        .get("count")
        .and_then(Value::as_i64)
        .filter(|ms| *ms > 0 && *ms < at.saturating_add(FAR_MS))
}

pub fn is_quiet(card: &ProjectCard, now_ms: i64) -> bool {
    card.parked.is_empty()
        && card.waiting == 0
        && !card
            .runs
            .iter()
            .any(|r| r.outcome.is_none() || now_ms - r.started_ms < QUIET_MS)
}

pub fn outcome_ink(outcome: Option<&str>) -> Ink {
    match outcome {
        None | Some("parked") => Ink::Working,
        Some("pass") => Ink::Done,
        Some("issues" | "blocked") => Ink::Needs,
        Some("failed") => Ink::Expired,
        Some(_) => Ink::TextFaint,
    }
}

pub fn outcome_word(outcome: Option<&str>) -> &'static str {
    match outcome {
        None => t::bots::board_outcome_running(),
        Some("pass") => t::bots::board_outcome_pass(),
        Some("issues") => t::bots::board_outcome_issues(),
        Some("blocked") => t::bots::board_outcome_blocked(),
        Some("parked") => t::bots::board_outcome_parked(),
        Some("failed") => t::bots::board_outcome_failed(),
        Some(_) => t::bots::board_outcome_interrupted(),
    }
}

pub fn level_word(level: &str) -> String {
    match level {
        "active" => t::bots::board_level_active().to_owned(),
        "review_only" => t::bots::board_level_review_only().to_owned(),
        "watch" => t::bots::board_level_watch().to_owned(),
        "off" => t::bots::board_level_off().to_owned(),
        other => other.to_owned(),
    }
}

pub fn grant_line_in(ends_ms: i64, now_ms: i64, offset: i64) -> String {
    t::bots::board_grant_ends(&crate::chat::message_meta::date_text(
        now_ms as f64 / 1000.0,
        ends_ms as f64 / 1000.0,
        offset,
    ))
}

pub fn grant_line(ends_ms: i64, now_ms: i64) -> String {
    let at = ends_ms as f64 / 1000.0;
    grant_line_in(
        ends_ms,
        now_ms,
        notchling_engine::pages::clock::local_offset_secs(at),
    )
}

pub fn run_line(run: &RunRow, now_ms: i64) -> String {
    let or_dash = |s: &str| {
        if s.is_empty() {
            "-".to_owned()
        } else {
            s.to_owned()
        }
    };
    let (machine, tool) = (or_dash(&run.machine), or_dash(&run.tool));
    if now_ms - run.started_ms < 60_000 {
        t::bots::board_run_line_now(&machine, &tool)
    } else {
        let when = crate::chat::format::age(now_ms, run.started_ms);
        t::bots::board_run_line(&when, &machine, &tool)
    }
}

pub fn parked_line(row: &ParkedRow, now_ms: i64) -> String {
    match row.resets_ms {
        None => t::bots::board_parked_unknown().to_owned(),
        Some(ms) if ms <= now_ms => t::bots::board_parked_due().to_owned(),
        Some(ms) => t::bots::board_parked_resumes(&crate::chat::format::duration(
            (ms - now_ms) as f64 / 1000.0,
        )),
    }
}

pub fn project_dot(card: &ProjectCard) -> Ink {
    if card.paused {
        Ink::TextFaint
    } else if card.waiting > 0 {
        Ink::Needs
    } else if !card.parked.is_empty() {
        Ink::Working
    } else {
        outcome_ink(card.runs.first().and_then(|r| r.outcome.as_deref()))
    }
}
