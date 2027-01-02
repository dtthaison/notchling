use std::fmt;

use super::model::{ActiveHours, Trigger, TriggerKind};
use super::templates::TEMPLATES;

pub const MAX_TRIGGERS: usize = 10;
const MINUTE_MS: i64 = 60_000;
const DAY_SEARCH: i64 = 366 * 8;
const WINDOW_RETRIES: usize = 2000;
const CATCH_UP_CAP: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerError {
    Empty(&'static str),
    Cron(String),
    TooFrequent,
    TimeZone(String),
    Hours,
    Share,
    TooMany,
}

impl fmt::Display for TriggerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TriggerError::Empty(what) => write!(f, "{what} is empty"),
            TriggerError::Cron(why) => write!(f, "cron: {why}"),
            TriggerError::TooFrequent => write!(f, "a schedule fires at most once an hour"),
            TriggerError::TimeZone(tz) => write!(f, "unknown time zone {tz}"),
            TriggerError::Hours => write!(f, "active hours must be 0 to 24"),
            TriggerError::Share => write!(f, "a share is at most 100"),
            TriggerError::TooMany => write!(f, "a bot has at most {MAX_TRIGGERS} triggers"),
        }
    }
}

impl std::error::Error for TriggerError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub fire_at: i64,
    pub merged_missed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Idle,
    Skipped { fire_at: i64 },
    Fire(Due),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CronSpec {
    minute: u64,
    hour: u64,
    dom: u64,
    month: u64,
    dow: u64,
    dom_star: bool,
    dow_star: bool,
}

const MONTHS: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: &[&str] = &["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn number(text: &str, names: &[&str], names_from: u32) -> Option<u32> {
    if let Ok(n) = text.parse::<u32>() {
        return Some(n);
    }
    let lower = text.to_ascii_lowercase();
    names
        .iter()
        .position(|n| *n == lower)
        .map(|i| i as u32 + names_from)
}

fn parse_field(
    text: &str,
    min: u32,
    max: u32,
    names: &[&str],
    names_from: u32,
) -> Result<(u64, bool), TriggerError> {
    let bad = |why: &str| TriggerError::Cron(format!("{why} in '{text}'"));
    if text.is_empty() {
        return Err(bad("empty field"));
    }
    let mut bits = 0u64;
    let mut star = false;
    for part in text.split(',') {
        let (base, step) = match part.split_once('/') {
            Some((base, step)) => {
                let step: u32 = step.parse().map_err(|_| bad("bad step"))?;
                if step == 0 {
                    return Err(bad("zero step"));
                }
                (base, Some(step))
            }
            None => (part, None),
        };
        let (lo, hi) = if base == "*" {
            if step.is_none() && text == "*" {
                star = true;
            }
            (min, max)
        } else if let Some((a, b)) = base.split_once('-') {
            let a = number(a, names, names_from).ok_or_else(|| bad("bad range"))?;
            let b = number(b, names, names_from).ok_or_else(|| bad("bad range"))?;
            (a, b)
        } else {
            let a = number(base, names, names_from).ok_or_else(|| bad("bad value"))?;
            if step.is_some() {
                (a, max)
            } else {
                (a, a)
            }
        };
        if lo < min || hi > max || lo > hi {
            return Err(bad("out of range"));
        }
        let mut v = lo;
        let step = step.unwrap_or(1).max(1);
        while v <= hi {
            bits |= 1u64 << v;
            v = match v.checked_add(step) {
                Some(next) => next,
                None => break,
            };
        }
    }
    Ok((bits, star))
}

pub fn parse_cron(expr: &str) -> Result<CronSpec, TriggerError> {
    let spec = read_cron(expr)?;
    if spec.minute.count_ones() != 1 {
        return Err(TriggerError::TooFrequent);
    }
    Ok(spec)
}

fn ships_with_a_bot(recipe: &str, expr: &str) -> bool {
    TEMPLATES
        .iter()
        .flat_map(|t| t.bots.iter())
        .flat_map(|b| b.schedules.iter())
        .any(|s| s.recipe == recipe && s.cron == expr)
}

fn read_cron(expr: &str) -> Result<CronSpec, TriggerError> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(TriggerError::Cron("needs 5 fields".to_string()));
    }
    let (minute, _) = parse_field(fields[0], 0, 59, &[], 0)?;
    let (hour, _) = parse_field(fields[1], 0, 23, &[], 0)?;
    let (dom, dom_star) = parse_field(fields[2], 1, 31, &[], 0)?;
    let (month, _) = parse_field(fields[3], 1, 12, MONTHS, 1)?;
    let (dow7, dow_star) = parse_field(fields[4], 0, 7, WEEKDAYS, 0)?;
    let dow = (dow7 & 0x7f) | ((dow7 >> 7) & 1);
    Ok(CronSpec {
        minute,
        hour,
        dom,
        month,
        dow,
        dom_star,
        dow_star,
    })
}

pub fn parse_tz(tz: &str) -> Result<i64, TriggerError> {
    let bad = || TriggerError::TimeZone(tz.to_string());
    let text = tz.trim();
    let rest = text
        .strip_prefix("UTC")
        .or_else(|| text.strip_prefix("utc"))
        .or_else(|| text.strip_prefix("GMT"))
        .unwrap_or(text);
    if rest.is_empty() || rest == "Z" {
        return if text.is_empty() { Err(bad()) } else { Ok(0) };
    }
    let (sign, digits) = match rest.as_bytes().first() {
        Some(b'+') => (1, &rest[1..]),
        Some(b'-') => (-1, &rest[1..]),
        _ => return Err(bad()),
    };
    if !digits.is_ascii() {
        return Err(bad());
    }
    let (h, m) = if let Some((h, m)) = digits.split_once(':') {
        (h, m)
    } else if digits.len() == 4 {
        (&digits[..2], &digits[2..])
    } else {
        (digits, "0")
    };
    let h: i64 = h.parse().map_err(|_| bad())?;
    let m: i64 = m.parse().map_err(|_| bad())?;
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return Err(bad());
    }
    Ok(sign * (h * 60 + m))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn civil_to_ms(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    offset_min: i64,
) -> i64 {
    ((days_from_civil(year, month, day) * 1440 + hour * 60 + minute) - offset_min) * MINUTE_MS
}

fn day_matches(spec: &CronSpec, day: i64) -> bool {
    let (_, month, dom) = civil_from_days(day);
    if spec.month & (1u64 << month) == 0 {
        return false;
    }
    let dow = (day + 4).rem_euclid(7);
    let dom_ok = spec.dom & (1u64 << dom) != 0;
    let dow_ok = spec.dow & (1u64 << dow) != 0;
    match (spec.dom_star, spec.dow_star) {
        (true, true) => true,
        (true, false) => dow_ok,
        (false, true) => dom_ok,
        (false, false) => dom_ok || dow_ok,
    }
}

fn next_cron(spec: &CronSpec, offset_min: i64, after: i64) -> Option<i64> {
    let local_min = (after.div_euclid(MINUTE_MS) + 1) + offset_min;
    let first_day = local_min.div_euclid(1440);
    let from_minute = local_min.rem_euclid(1440);
    for step in 0..DAY_SEARCH {
        let day = first_day + step;
        if !day_matches(spec, day) {
            continue;
        }
        let start = if step == 0 { from_minute } else { 0 };
        for hour in 0..24i64 {
            if spec.hour & (1u64 << hour) == 0 {
                continue;
            }
            let found = (0..60i64)
                .filter(|minute| spec.minute & (1u64 << minute) != 0)
                .map(|minute| hour * 60 + minute)
                .find(|at| *at >= start);
            if let Some(at) = found {
                return Some((day * 1440 + at - offset_min) * MINUTE_MS);
            }
        }
    }
    None
}

fn in_hours(hours: &ActiveHours, offset_min: i64, at: i64) -> bool {
    let local = at.div_euclid(MINUTE_MS) + offset_min;
    let hour = (local.rem_euclid(1440) / 60) as u8;
    if hours.start_hour == hours.end_hour {
        return true;
    }
    if hours.start_hour < hours.end_hour {
        hour >= hours.start_hour && hour < hours.end_hour
    } else {
        hour >= hours.start_hour || hour < hours.end_hour
    }
}

pub fn validate_trigger(trigger: &Trigger) -> Result<(), TriggerError> {
    if trigger.id.is_empty() {
        return Err(TriggerError::Empty("id"));
    }
    if trigger.recipe.is_empty() {
        return Err(TriggerError::Empty("recipe"));
    }
    if trigger.budget_share > 100 {
        return Err(TriggerError::Share);
    }
    if let Some(h) = &trigger.active_hours {
        if h.start_hour > 24 || h.end_hour > 24 {
            return Err(TriggerError::Hours);
        }
    }
    match &trigger.kind {
        TriggerKind::Cron { expr, tz } => {
            if ships_with_a_bot(&trigger.recipe, expr) {
                read_cron(expr)?;
            } else {
                parse_cron(expr)?;
            }
            parse_tz(tz)?;
        }
        TriggerKind::Event { name } if name.is_empty() => return Err(TriggerError::Empty("event")),
        _ => {}
    }
    Ok(())
}

pub fn next_fire(trigger: &Trigger, after: i64) -> Option<i64> {
    match &trigger.kind {
        TriggerKind::Cron { expr, tz } => {
            let spec = read_cron(expr).ok()?;
            let offset = parse_tz(tz).ok()?;
            let mut cursor = after;
            for _ in 0..WINDOW_RETRIES {
                let at = next_cron(&spec, offset, cursor)?;
                match &trigger.active_hours {
                    Some(h) if !in_hours(h, offset, at) => cursor = at,
                    _ => return Some(at),
                }
            }
            None
        }
        TriggerKind::OneOff { at } => (*at > after).then_some(*at),
        TriggerKind::Event { .. } | TriggerKind::Manual => None,
    }
}

pub fn due(trigger: &Trigger, last_fired: Option<i64>, now: i64, running: bool) -> Decision {
    if !trigger.on {
        return Decision::Idle;
    }
    let (fire_at, missed) = match &trigger.kind {
        TriggerKind::Cron { .. } => {
            let mut cursor = last_fired.unwrap_or(trigger.since);
            let mut count = 0u32;
            let mut last = None;
            while count < CATCH_UP_CAP {
                match next_fire(trigger, cursor) {
                    Some(at) if at <= now => {
                        last = Some(at);
                        cursor = at;
                        count += 1;
                    }
                    _ => break,
                }
            }
            match last {
                Some(at) => (at, count - 1),
                None => return Decision::Idle,
            }
        }
        TriggerKind::OneOff { at } => {
            if *at > now || last_fired.is_some_and(|l| l >= *at) {
                return Decision::Idle;
            }
            (*at, 0)
        }
        TriggerKind::Event { .. } | TriggerKind::Manual => return Decision::Idle,
    };
    if running {
        return Decision::Skipped { fire_at };
    }
    Decision::Fire(Due {
        fire_at,
        merged_missed: missed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::model::{CatchUp, Overlap};

    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;

    fn cron(expr: &str, tz: &str) -> Trigger {
        Trigger {
            id: "t1".to_string(),
            bot: "reviewer".to_string(),
            project: "p".to_string(),
            kind: TriggerKind::Cron {
                expr: expr.to_string(),
                tz: tz.to_string(),
            },
            recipe: "digest".to_string(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 0,
            on: true,
            since: 0,
        }
    }

    fn ms(y: i64, mo: i64, d: i64, h: i64, mi: i64) -> i64 {
        civil_to_ms(y, mo, d, h, mi, 0)
    }

    #[test]
    fn civil_round_trips() {
        for z in [-800_000, -1, 0, 1, 11_017, 20_787, 50_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn daily_cron_fires_next_day() {
        let t = cron("0 9 * * *", "UTC");
        let after = ms(2026, 11, 29, 9, 0);
        assert_eq!(next_fire(&t, after), Some(ms(2026, 11, 30, 9, 0)));
        assert_eq!(next_fire(&t, after - 1), Some(ms(2026, 11, 29, 9, 0)));
    }

    #[test]
    fn time_zone_offset_shifts_the_fire() {
        let t = cron("0 9 * * *", "UTC+7");
        assert_eq!(
            next_fire(&t, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 11, 29, 2, 0))
        );
        let west = cron("30 9 * * *", "-05:30");
        assert_eq!(
            next_fire(&west, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 11, 29, 15, 0))
        );
    }

    #[test]
    fn weekday_lists_ranges_and_names() {
        let weekdays = cron("0 9 * * 1-5", "UTC");
        let friday = ms(2026, 11, 27, 9, 0);
        assert_eq!(next_fire(&weekdays, friday), Some(ms(2026, 11, 30, 9, 0)));
        let named = cron("0 9 * * mon", "UTC");
        assert_eq!(next_fire(&named, friday), Some(ms(2026, 11, 30, 9, 0)));
        let sunday7 = cron("0 9 * * 7", "UTC");
        assert_eq!(next_fire(&sunday7, friday), Some(ms(2026, 11, 29, 9, 0)));
        let list = cron("0 8,16 * * *", "UTC");
        assert_eq!(
            next_fire(&list, ms(2026, 11, 29, 8, 0)),
            Some(ms(2026, 11, 29, 16, 0))
        );
    }

    #[test]
    fn steps_and_months() {
        let every_6h = cron("0 */6 * * *", "UTC");
        assert_eq!(
            next_fire(&every_6h, ms(2026, 11, 29, 6, 0)),
            Some(ms(2026, 11, 29, 12, 0))
        );
        let monthly = cron("0 0 1 jan,jul *", "UTC");
        assert_eq!(
            next_fire(&monthly, ms(2026, 11, 29, 0, 0)),
            Some(ms(2027, 1, 1, 0, 0))
        );
        let leap = cron("0 0 29 2 *", "UTC");
        assert_eq!(
            next_fire(&leap, ms(2026, 11, 29, 0, 0)),
            Some(ms(2028, 2, 29, 0, 0))
        );
    }

    #[test]
    fn day_of_month_and_weekday_both_set_means_either() {
        let t = cron("0 0 15 * fri", "UTC");
        assert_eq!(
            next_fire(&t, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 12, 4, 0, 0))
        );
    }

    #[test]
    fn a_schedule_that_ships_with_a_bot_may_fire_more_than_once_an_hour() {
        let queue = crate::bots::templates::planner()
            .triggers("p", ms(2026, 11, 29, 8, 3))
            .remove(0);
        assert_eq!(validate_trigger(&queue), Ok(()));
        assert_eq!(
            next_fire(&queue, ms(2026, 11, 29, 8, 3)),
            Some(ms(2026, 11, 29, 8, 5))
        );
        assert_eq!(
            next_fire(&queue, ms(2026, 11, 29, 8, 55)),
            Some(ms(2026, 11, 29, 9, 0))
        );
        assert_eq!(
            next_fire(&queue, ms(2026, 11, 29, 23, 58)),
            Some(ms(2026, 11, 30, 0, 0))
        );
        let mut own = queue.clone();
        own.recipe = "mine".to_string();
        assert_eq!(validate_trigger(&own), Err(TriggerError::TooFrequent));
        let mut faster = queue;
        faster.kind = TriggerKind::Cron {
            expr: "* * * * *".to_string(),
            tz: "UTC".to_string(),
        };
        assert_eq!(validate_trigger(&faster), Err(TriggerError::TooFrequent));
    }

    #[test]
    fn every_trigger_that_ships_with_a_bot_is_accepted() {
        for spec in crate::bots::templates::TEMPLATES
            .iter()
            .flat_map(|t| t.bots.iter())
        {
            for trigger in spec.triggers("p", 0) {
                assert_eq!(validate_trigger(&trigger), Ok(()), "{}", trigger.id);
            }
        }
    }

    #[test]
    fn refuses_bad_and_frequent_schedules() {
        for bad in [
            "* * * *",
            "61 * * * *",
            "0 24 * * *",
            "0 0 0 * *",
            "0 0 * 13 *",
            "x * * * *",
            "0 */0 * * *",
        ] {
            assert!(
                matches!(parse_cron(bad), Err(TriggerError::Cron(_))),
                "{bad}"
            );
        }
        for frequent in ["* * * * *", "*/15 * * * *", "0,30 * * * *"] {
            assert_eq!(
                parse_cron(frequent),
                Err(TriggerError::TooFrequent),
                "{frequent}"
            );
        }
        assert!(parse_cron("0 * * * *").is_ok());
        assert!(matches!(
            validate_trigger(&cron("0 9 * * *", "Mars/Base")),
            Err(TriggerError::TimeZone(_))
        ));
        let mut shared = cron("0 9 * * *", "UTC");
        shared.budget_share = 101;
        assert_eq!(validate_trigger(&shared), Err(TriggerError::Share));
        shared.budget_share = 100;
        assert_eq!(validate_trigger(&shared), Ok(()));
    }

    #[test]
    fn time_zone_forms() {
        assert_eq!(parse_tz("UTC"), Ok(0));
        assert_eq!(parse_tz("Z"), Ok(0));
        assert_eq!(parse_tz("+07:00"), Ok(420));
        assert_eq!(parse_tz("UTC-5"), Ok(-300));
        assert_eq!(parse_tz("+0530"), Ok(330));
        assert!(parse_tz("").is_err());
        assert!(parse_tz("+25:00").is_err());
        assert!(parse_tz("Europe/Berlin").is_err());
    }

    #[test]
    fn missed_runs_merge_into_one() {
        let t = cron("0 9 * * *", "UTC");
        let last = ms(2026, 11, 20, 9, 0);
        let now = ms(2026, 11, 25, 10, 0);
        assert_eq!(
            due(&t, Some(last), now, false),
            Decision::Fire(Due {
                fire_at: ms(2026, 11, 25, 9, 0),
                merged_missed: 4,
            })
        );
    }

    #[test]
    fn nothing_due_before_the_next_fire() {
        let t = cron("0 9 * * *", "UTC");
        let last = ms(2026, 11, 25, 9, 0);
        assert_eq!(due(&t, Some(last), last + 5 * HOUR, false), Decision::Idle);
        assert_eq!(
            due(&t, Some(last), last + DAY, false),
            Decision::Fire(Due {
                fire_at: last + DAY,
                merged_missed: 0,
            })
        );
    }

    #[test]
    fn first_run_counts_from_since() {
        let mut t = cron("0 9 * * *", "UTC");
        t.since = ms(2026, 11, 25, 12, 0);
        assert_eq!(due(&t, None, ms(2026, 11, 26, 8, 0), false), Decision::Idle);
        assert_eq!(
            due(&t, None, ms(2026, 11, 26, 9, 30), false),
            Decision::Fire(Due {
                fire_at: ms(2026, 11, 26, 9, 0),
                merged_missed: 0,
            })
        );
    }

    #[test]
    fn overlap_skips_while_running() {
        let t = cron("0 9 * * *", "UTC");
        let last = ms(2026, 11, 25, 9, 0);
        assert_eq!(
            due(&t, Some(last), last + DAY + HOUR, true),
            Decision::Skipped {
                fire_at: last + DAY
            }
        );
    }

    #[test]
    fn paused_trigger_is_idle() {
        let mut t = cron("0 9 * * *", "UTC");
        t.on = false;
        assert_eq!(
            due(&t, Some(0), ms(2026, 11, 29, 9, 0), false),
            Decision::Idle
        );
    }

    #[test]
    fn active_hours_skip_fires_outside_the_window() {
        let mut t = cron("0 */6 * * *", "UTC");
        t.active_hours = Some(ActiveHours {
            start_hour: 8,
            end_hour: 20,
        });
        assert_eq!(
            next_fire(&t, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 11, 29, 12, 0))
        );
        let mut night = cron("0 */6 * * *", "UTC");
        night.active_hours = Some(ActiveHours {
            start_hour: 20,
            end_hour: 8,
        });
        assert_eq!(
            next_fire(&night, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 11, 29, 6, 0))
        );
    }

    #[test]
    fn active_hours_use_the_trigger_zone() {
        let mut t = cron("0 * * * *", "UTC+7");
        t.active_hours = Some(ActiveHours {
            start_hour: 9,
            end_hour: 10,
        });
        assert_eq!(
            next_fire(&t, ms(2026, 11, 29, 0, 0)),
            Some(ms(2026, 11, 29, 2, 0))
        );
    }

    #[test]
    fn one_off_fires_once() {
        let mut t = cron("0 9 * * *", "UTC");
        t.kind = TriggerKind::OneOff { at: 1_000 };
        assert_eq!(next_fire(&t, 0), Some(1_000));
        assert_eq!(next_fire(&t, 1_000), None);
        assert_eq!(due(&t, None, 999, false), Decision::Idle);
        assert_eq!(
            due(&t, None, 5_000, false),
            Decision::Fire(Due {
                fire_at: 1_000,
                merged_missed: 0,
            })
        );
        assert_eq!(due(&t, Some(1_000), 5_000, false), Decision::Idle);
    }

    #[test]
    fn events_and_manual_never_fire_by_clock() {
        let mut t = cron("0 9 * * *", "UTC");
        t.kind = TriggerKind::Event {
            name: "pr.head".to_string(),
        };
        assert_eq!(next_fire(&t, 0), None);
        assert_eq!(due(&t, None, i64::MAX / 2, false), Decision::Idle);
        t.kind = TriggerKind::Manual;
        assert_eq!(due(&t, None, i64::MAX / 2, false), Decision::Idle);
    }

    #[test]
    fn a_multibyte_zone_and_a_huge_step_are_refused_not_panics() {
        assert!(parse_tz("+1\u{e9}2").is_err());
        assert!(parse_tz("+\u{e9}\u{e9}\u{e9}\u{e9}").is_err());
        assert!(parse_cron("0 5/4294967295 * * *").is_ok());
        assert!(parse_cron("0 0-23/4294967295 * * *").is_ok());
    }

    #[test]
    fn trigger_cap_is_ten() {
        assert_eq!(MAX_TRIGGERS, 10);
    }
}
