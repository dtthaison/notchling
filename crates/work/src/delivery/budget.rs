use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const DAY_SECS: u64 = 86_400;
pub const WEEK_SECS: u64 = 7 * DAY_SECS;
pub const MAX_TOKENS: u64 = 1_000_000_000_000;
pub const MAX_DOLLARS: f64 = 1_000_000.0;
pub const REASON: &str = "budget";

const MONDAY_OFFSET_DAYS: u64 = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Budget {
    #[serde(skip_serializing_if = "is_zero")]
    pub daily_tokens: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub weekly_tokens: u64,
    #[serde(skip_serializing_if = "no_dollars")]
    pub daily_dollars: f64,
    #[serde(skip_serializing_if = "no_dollars")]
    pub weekly_dollars: f64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn no_dollars(value: &f64) -> bool {
    *value == 0.0
}

impl Budget {
    pub fn is_unset(&self) -> bool {
        self.daily_tokens == 0
            && self.weekly_tokens == 0
            && self.daily_dollars == 0.0
            && self.weekly_dollars == 0.0
            && self.extra.is_empty()
    }

    pub fn limits_nothing(&self) -> bool {
        self.daily_tokens == 0
            && self.weekly_tokens == 0
            && self.daily_dollars == 0.0
            && self.weekly_dollars == 0.0
    }

    pub fn valid(&self) -> Result<(), (&'static str, &'static str)> {
        if self.daily_tokens > MAX_TOKENS {
            return Err(("budget.dailyTokens", "is too large"));
        }
        if self.weekly_tokens > MAX_TOKENS {
            return Err(("budget.weeklyTokens", "is too large"));
        }
        for (field, value) in [
            ("budget.dailyDollars", self.daily_dollars),
            ("budget.weeklyDollars", self.weekly_dollars),
        ] {
            if !value.is_finite() || !(0.0..=MAX_DOLLARS).contains(&value) {
                return Err((field, "must be a dollar amount from 0 up"));
            }
        }
        if self.daily_tokens > 0 && self.weekly_tokens > 0 && self.daily_tokens > self.weekly_tokens
        {
            return Err(("budget.dailyTokens", "is more than the weekly budget"));
        }
        if self.daily_dollars > 0.0
            && self.weekly_dollars > 0.0
            && self.daily_dollars > self.weekly_dollars
        {
            return Err(("budget.dailyDollars", "is more than the weekly budget"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    pub at: u64,
    pub tokens: u64,
    pub dollars: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub day_tokens: u64,
    pub week_tokens: u64,
    pub day_dollars: f64,
    pub week_dollars: f64,
}

pub fn day_start(now: u64) -> u64 {
    now - now % DAY_SECS
}

pub fn week_start(now: u64) -> u64 {
    let day = now / DAY_SECS;
    (day - (day + MONDAY_OFFSET_DAYS) % 7) * DAY_SECS
}

pub fn totals(uses: &[Use], now: u64) -> Totals {
    let day = day_start(now);
    let week = week_start(now);
    let mut out = Totals::default();
    for used in uses.iter().filter(|u| u.at <= now) {
        if used.at >= week {
            out.week_tokens = out.week_tokens.saturating_add(used.tokens);
            out.week_dollars += used.dollars;
        }
        if used.at >= day {
            out.day_tokens = out.day_tokens.saturating_add(used.tokens);
            out.day_dollars += used.dollars;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Limit {
    DailyTokens,
    WeeklyTokens,
    DailyDollars,
    WeeklyDollars,
}

impl Limit {
    pub fn daily(self) -> bool {
        matches!(self, Limit::DailyTokens | Limit::DailyDollars)
    }

    pub fn key(self) -> &'static str {
        match self {
            Limit::DailyTokens => "dailyTokens",
            Limit::WeeklyTokens => "weeklyTokens",
            Limit::DailyDollars => "dailyDollars",
            Limit::WeeklyDollars => "weeklyDollars",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spent {
    pub limits: Vec<Limit>,
    pub resets_at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    pub totals: Totals,
    pub spent: Option<Spent>,
}

pub fn standing(budget: &Budget, uses: &[Use], now: u64) -> Standing {
    let totals = totals(uses, now);
    let mut limits = Vec::new();
    let mut over = |on: bool, limit: Limit| {
        if on {
            limits.push(limit);
        }
    };
    over(
        budget.daily_tokens > 0 && totals.day_tokens >= budget.daily_tokens,
        Limit::DailyTokens,
    );
    over(
        budget.weekly_tokens > 0 && totals.week_tokens >= budget.weekly_tokens,
        Limit::WeeklyTokens,
    );
    over(
        budget.daily_dollars > 0.0 && totals.day_dollars >= budget.daily_dollars,
        Limit::DailyDollars,
    );
    over(
        budget.weekly_dollars > 0.0 && totals.week_dollars >= budget.weekly_dollars,
        Limit::WeeklyDollars,
    );
    let resets_at = limits
        .iter()
        .map(|limit| {
            if limit.daily() {
                day_start(now) + DAY_SECS
            } else {
                week_start(now) + WEEK_SECS
            }
        })
        .max();
    Standing {
        totals,
        spent: resets_at.map(|resets_at| Spent { limits, resets_at }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Autonomous,
    User,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Admit {
    Go,
    Warn(Spent),
    Wait(Spent),
}

pub fn admit(standing: &Standing, origin: Origin) -> Admit {
    match (&standing.spent, origin) {
        (None, _) => Admit::Go,
        (Some(spent), Origin::User) => Admit::Warn(spent.clone()),
        (Some(spent), Origin::Autonomous) => Admit::Wait(spent.clone()),
    }
}

pub fn held(budget: &Budget, uses: Option<&[Use]>, now: u64) -> bool {
    if budget.limits_nothing() {
        return false;
    }
    match uses {
        None => true,
        Some(uses) => standing(budget, uses, now).spent.is_some(),
    }
}
