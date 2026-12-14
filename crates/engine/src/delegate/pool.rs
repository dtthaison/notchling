use super::options::Tool;
use super::quota::{Out, Verdict};
use super::quota_switch::ModelQuota;
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const FULL_AT: f64 = 85.0;
pub const BUSY_AT: f64 = 70.0;
pub const GEMINI_JOBS: u32 = 2;
const BAND: f64 = 10.0;
const SPREAD: f64 = 10.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolAccount {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub reachable: bool,
    pub signed_out: bool,
    pub session: Option<f64>,
    pub week: Option<f64>,
    pub hits: Vec<ModelQuota>,
    #[serde(default)]
    pub jobs: u32,
    #[serde(default)]
    pub gemini_jobs: u32,
    #[serde(default)]
    pub resets_at: Option<f64>,
    #[serde(default)]
    pub off: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<PoolUse>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolUse {
    pub name: String,
    pub session: Option<f64>,
    pub week: Option<f64>,
}

impl PoolUse {
    fn used(&self) -> Option<f64> {
        match (self.session, self.week) {
            (Some(session), Some(week)) => Some(session.max(week)),
            (session, week) => session.or(week),
        }
    }
}

impl PoolAccount {
    pub fn used_for(&self, tool: Tool, model: &str) -> Option<f64> {
        let wanted = (tool == Tool::Agy)
            .then(|| super::quota::pool_name(tool, model))
            .flatten();
        let own = wanted.and_then(|wanted| {
            self.pools
                .iter()
                .find(|p| super::quota::pool_matches(wanted, &p.name))
        });
        match own {
            Some(pool) => pool.used().or_else(|| self.used()),
            None => self.used(),
        }
    }

    pub(super) fn capped(&self, tool: Tool, model: &str) -> Option<String> {
        let used = self.used_for(tool, model);
        if tool == Tool::Agy
            && model.to_ascii_lowercase().starts_with("gemini")
            && self.gemini_jobs >= GEMINI_JOBS
        {
            return Some(notchling_locale::delegate::pool_capped_gemini(
                &self.label,
                &self.gemini_jobs.to_string(),
            ));
        }
        if self.jobs >= 1 && used.is_some_and(|used| used >= BUSY_AT) {
            return Some(notchling_locale::delegate::pool_capped_busy(
                &self.label,
                &format!("{}", used.unwrap_or_default().round() as i64),
                &self.jobs.to_string(),
            ));
        }
        None
    }

    fn band(&self, tool: Tool, model: &str) -> i64 {
        match self.used_for(tool, model) {
            Some(used) => ((used + SPREAD * f64::from(self.jobs)) / BAND).floor() as i64,
            None => i64::MAX,
        }
    }

    pub fn used(&self) -> Option<f64> {
        match (self.session, self.week) {
            (Some(session), Some(week)) => Some(session.max(week)),
            (session, week) => session.or(week),
        }
    }

    fn blocked_until(&self, tool: Tool, model: &str, now: f64) -> Option<f64> {
        self.hits
            .iter()
            .filter(|hit| hit.applies(tool, model, now))
            .map(|hit| hit.expires_at)
            .max_by(f64::total_cmp)
    }

    pub fn usage_text(&self) -> String {
        let text = self.limits_text();
        if self.jobs == 0 {
            return text;
        }
        notchling_locale::delegate::pool_reason_jobs(&text, &self.jobs.to_string())
    }

    fn limits_text(&self) -> String {
        let percent = |v: f64| format!("{}", v.round() as i64);
        let who = self.label.as_str();
        match (self.session, self.week) {
            (Some(s), Some(w)) => {
                notchling_locale::delegate::pool_usage_both(who, &percent(s), &percent(w))
            }
            (Some(s), None) => notchling_locale::delegate::pool_usage_session(who, &percent(s)),
            (None, Some(w)) => notchling_locale::delegate::pool_usage_week(who, &percent(w)),
            (None, None) => notchling_locale::delegate::pool_usage_unknown(who),
        }
    }
}

pub trait Pool: Send + Sync {
    fn accounts(&self, tool: Tool, deadline: Instant) -> Vec<PoolAccount>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub reason: String,
    pub skipped: Vec<String>,
}

pub struct Ranking {
    pub best: Option<Seat>,
    pub next_reset: Option<f64>,
    pub capped: bool,
    pub only_off: bool,
}

pub fn rank(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    caller: Option<&str>,
    base_room: bool,
    now: f64,
) -> Ranking {
    let mut next_reset: Option<f64> = None;
    let mut skipped: Vec<String> = Vec::new();
    let mut capped = false;
    let mut off = 0usize;
    let mut ranked: Vec<(usize, &PoolAccount)> = Vec::new();
    for (order, account) in accounts.iter().enumerate() {
        if account.off {
            off += 1;
            skipped.push(notchling_locale::delegate::pool_off(&account.label));
            continue;
        }
        if !account.reachable || account.signed_out || (account.active && !base_room) {
            continue;
        }
        if let Some(until) = account.blocked_until(tool, model, now) {
            next_reset = Some(next_reset.map_or(until, |at| at.min(until)));
            continue;
        }
        if account
            .used_for(tool, model)
            .is_some_and(|used| used >= FULL_AT)
        {
            continue;
        }
        if let Some(why) = account.capped(tool, model) {
            skipped.push(why);
            capped = true;
            continue;
        }
        ranked.push((order, account));
    }
    if ranked.len() > 1 {
        if let Some(caller) = caller {
            ranked.retain(|(_, account)| account.id != caller);
        }
    }
    let reset_of = |x: &PoolAccount| {
        x.resets_at
            .filter(|at| *at > now)
            .map_or(f64::MAX, |at| at - now)
    };
    ranked.sort_by(|(oa, a), (ob, b)| {
        a.band(tool, model)
            .cmp(&b.band(tool, model))
            .then(reset_of(a).total_cmp(&reset_of(b)))
            .then(b.active.cmp(&a.active))
            .then(oa.cmp(ob))
    });
    let best = ranked.first().map(|(_, best)| Seat {
        id: best.id.clone(),
        label: best.label.clone(),
        active: best.active,
        reason: best.usage_text(),
        skipped,
    });
    Ranking {
        best,
        next_reset,
        capped,
        only_off: off > 0 && off == accounts.len(),
    }
}

pub fn seat_progress(
    tool: Tool,
    accounts: &[PoolAccount],
    model: &str,
    now: f64,
) -> super::quota_switch::Progress {
    use super::quota_switch::Progress;
    match rank(tool, model, accounts, None, true, now).best {
        Some(seat) => Progress::Switched { account: seat.id },
        None => Progress::NoRoom {
            tried: accounts.iter().map(|a| a.id.clone()).collect(),
        },
    }
}

pub fn settle(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    base: Verdict,
    now: f64,
) -> (Verdict, Option<Seat>) {
    let base_room = base == Verdict::Room;
    let ranking = rank(tool, model, accounts, None, base_room, now);
    match ranking.best {
        Some(seat) => (Verdict::Room, Some(seat)),
        None => match base {
            Verdict::Room => (
                Verdict::Out(Out {
                    pool: tool.title().to_string(),
                    what: if ranking.only_off {
                        notchling_locale::delegate::pool_all_off().to_string()
                    } else if ranking.capped {
                        notchling_locale::delegate::pool_all_busy().to_string()
                    } else {
                        notchling_locale::delegate::pool_none_has_room().to_string()
                    },
                    resets_at: ranking.next_reset,
                }),
                None,
            ),
            other => (other, None),
        },
    }
}

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;
