use notchling_engine::bots::{templates, trigger::parse_tz};
use notchling_engine::pages::clock::{civil_at, local_offset_secs};
use notchling_locale::bots as words;
use serde_json::Value;

use super::model::{list, outcome_word};
use crate::chat::message_meta::date_text;

const MINUTE_MS: i64 = 60_000;
const DAY_SECS: i64 = 86_400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ScheduleRow {
    pub recipe: String,
    pub when: String,
    pub next: Option<String>,
    pub last: Option<String>,
}

pub(super) fn rows_of(reply: &Value, now: i64) -> Vec<ScheduleRow> {
    let offset = |ms| local_offset_secs(seconds(ms));
    list(reply, "triggers")
        .filter_map(|row| row_of(row, now, offset))
        .collect()
}

pub(super) fn row_of(row: &Value, now: i64, offset: impl Fn(i64) -> i64) -> Option<ScheduleRow> {
    let recipe = recipe_word(row["recipe"].as_str()?).to_owned();
    let next_ms = row["nextMs"].as_i64();
    let when = &row["when"];
    let when = match when["kind"].as_str()? {
        "cron" => cron_line(
            when["expr"].as_str()?,
            when["tz"].as_str()?,
            offset(next_ms.unwrap_or(now)),
        ),
        "at" => {
            let at = when["at"].as_i64()?;
            let date = local_date(now, at, &offset);
            let time = time_at(at, offset(at));
            words::board_schedule_once(&words::board_schedule_on_time(&date, &time))
        }
        "event" => words::board_schedule_event(when["event"].as_str()?),
        "manual" => words::board_schedule_manual().to_owned(),
        other => other.to_owned(),
    };
    let next = if row["on"].as_bool() == Some(false) {
        Some(words::board_schedule_off().to_owned())
    } else {
        next_ms.map(|at| next_line(now, at, &offset))
    };
    let last = last_line(row, now, &offset);
    Some(ScheduleRow {
        recipe,
        when,
        next,
        last,
    })
}

fn recipe_word(recipe: &str) -> &str {
    match recipe {
        templates::HEADS_RECIPE => words::board_schedule_recipe_heads(),
        templates::DIGEST_RECIPE => words::board_schedule_recipe_digest(),
        templates::PLAN_RECIPE => words::board_schedule_recipe_plan(),
        templates::PLAN_QUEUE_RECIPE => words::board_schedule_recipe_plan_queue(),
        templates::BUILD_BUG_RECIPE => words::board_schedule_recipe_build_bug(),
        templates::BUILD_FEATURE_RECIPE => words::board_schedule_recipe_build_feature(),
        templates::BUILD_DOCS_RECIPE => words::board_schedule_recipe_build_docs(),
        other => other,
    }
}

pub(super) fn cron_line(expr: &str, tz: &str, local_secs: i64) -> String {
    let fallback = || words::board_schedule_cron(expr, tz);
    let fields: Vec<_> = expr.split_whitespace().collect();
    let [minute, hour, "*", "*", days] = fields.as_slice() else {
        return fallback();
    };
    let every = minute
        .strip_prefix("*/")
        .and_then(|step| step.parse::<i64>().ok())
        .filter(|step| (1..60).contains(step) && 60 % step == 0);
    if let (Some(every), "*", "*") = (every, *hour, *days) {
        return words::board_schedule_minutes(&notchling_locale::fmt::count(every));
    }
    let (Ok(minute @ 0..=59), Ok(zone)) = (minute.parse::<i64>(), parse_tz(tz)) else {
        return fallback();
    };
    let local_minute = minute + local_secs.div_euclid(60) - zone;
    if *hour == "*" && *days == "*" {
        return words::board_schedule_hourly(&format!("{:02}", local_minute.rem_euclid(60)));
    }
    if *days != "1-5" && !days.eq_ignore_ascii_case("mon-fri") {
        return fallback();
    }
    let Ok(hour @ 0..=23) = hour.parse::<i64>() else {
        return fallback();
    };
    let time = hour * 60 + local_minute;
    if !(0..1440).contains(&time) {
        return fallback();
    }
    words::board_schedule_weekdays(&format!("{:02}:{:02}", time / 60, time % 60))
}

fn seconds(ms: i64) -> f64 {
    ms as f64 / 1000.0
}

fn time_at(ms: i64, offset: i64) -> String {
    let c = civil_at(seconds(ms), offset);
    format!("{:02}:{:02}", c.hour, c.minute)
}

fn local_day(ms: i64, offset: i64) -> i64 {
    (ms.div_euclid(1000) + offset).div_euclid(DAY_SECS)
}

fn local_date(now: i64, at: i64, offset: &impl Fn(i64) -> i64) -> String {
    date_text(
        seconds(now) + offset(now) as f64,
        seconds(at) + offset(at) as f64,
        0,
    )
}

pub(super) fn next_line(now: i64, at: i64, offset: &impl Fn(i64) -> i64) -> String {
    let remaining = at.saturating_sub(now);
    if remaining <= 0 {
        return words::board_schedule_due().to_owned();
    }
    if remaining < 60 * MINUTE_MS {
        let mins = (remaining + MINUTE_MS - 1) / MINUTE_MS;
        return words::board_schedule_in_minutes(&notchling_locale::fmt::count(mins));
    }
    let time = time_at(at, offset(at));
    match local_day(at, offset(at)) - local_day(now, offset(now)) {
        0 => words::board_schedule_today(&time),
        1 => words::board_schedule_tomorrow(&time),
        _ => words::board_schedule_on_date(&local_date(now, at, offset), &time),
    }
}

pub(super) fn skip_word(why: &str) -> &str {
    match why {
        "five_hour" => words::board_schedule_why_five_hour(),
        "weekly" => words::board_schedule_why_weekly(),
        "held" => words::board_schedule_why_held(),
        "overlap" => words::board_schedule_why_overlap(),
        "no_reading" => words::board_schedule_why_no_reading(),
        "no_account" => words::board_schedule_why_no_account(),
        "unusable" => words::board_schedule_why_unusable(),
        "no_grant" => words::board_schedule_why_no_grant(),
        "sessions" => words::board_schedule_why_sessions(),
        "sessions_in_project" => words::board_schedule_why_sessions_in_project(),
        "cards" => words::board_schedule_why_cards(),
        "lease" => words::board_schedule_why_lease(),
        "store" => words::board_schedule_why_store(),
        other => other,
    }
}

fn last_line(row: &Value, now: i64, offset: &impl Fn(i64) -> i64) -> Option<String> {
    let when = |at| {
        let time = time_at(at, offset(at));
        if local_day(at, offset(at)) == local_day(now, offset(now)) {
            words::board_schedule_at_time(&time)
        } else {
            words::board_schedule_on_time(&local_date(now, at, offset), &time)
        }
    };
    let run = &row["lastRun"];
    let started = run["startedMs"].as_i64();
    let skip = row["lastSkipMs"].as_i64().zip(row["lastSkipWhy"].as_str());
    if let Some((at, why)) = skip.filter(|&(at, _)| started.is_none_or(|start| at >= start)) {
        return Some(words::board_schedule_last_skip(&when(at), skip_word(why)));
    }
    started
        .map(|at| words::board_schedule_last_run(outcome_word(run["outcome"].as_str()), &when(at)))
}
