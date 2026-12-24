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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<PoolUse>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub login_failed: bool,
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
            return Some(crate::words::delegate::pool_capped_gemini(
                &self.label,
                &self.gemini_jobs.to_string(),
            ));
        }
        if self.jobs >= 1 && used.is_some_and(|used| used >= BUSY_AT) {
            return Some(crate::words::delegate::pool_capped_busy(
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

    fn used_in(&self, pool: &str) -> Option<f64> {
        self.pools
            .iter()
            .find(|p| super::quota::pool_matches(pool, &p.name))
            .and_then(PoolUse::used)
            .or_else(|| self.used())
    }

    fn out_in(&self, tool: Tool, pool: &str, now: f64) -> Option<Option<f64>> {
        if self.held {
            return Some(None);
        }
        let hit = self
            .hits
            .iter()
            .filter(|hit| {
                hit.expires_at > now
                    && (super::quota::pool_matches(&hit.out.pool, pool)
                        || (hit.model.is_none() && hit.out.pool == tool.title()))
            })
            .map(|hit| hit.expires_at)
            .max_by(f64::total_cmp);
        if hit.is_some() {
            return Some(hit);
        }
        self.used_in(pool)
            .filter(|used| *used >= FULL_AT)
            .map(|_| self.resets_at.filter(|at| *at > now))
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
        crate::words::delegate::pool_reason_jobs(&text, &self.jobs.to_string())
    }

    fn limits_text(&self) -> String {
        let percent = |v: f64| format!("{}", v.round() as i64);
        let who = self.label.as_str();
        match (self.session, self.week) {
            (Some(s), Some(w)) => {
                crate::words::delegate::pool_usage_both(who, &percent(s), &percent(w))
            }
            (Some(s), None) => crate::words::delegate::pool_usage_session(who, &percent(s)),
            (None, Some(w)) => crate::words::delegate::pool_usage_week(who, &percent(w)),
            (None, None) => crate::words::delegate::pool_usage_unknown(who),
        }
    }
}

pub trait HeldLogins: Send + Sync {
    fn held(&self) -> Vec<String>;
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

pub const ALL_OUT_LABEL: &str = "accounts";

pub fn every_seat_out(tool: Tool, pool: &str, accounts: &[PoolAccount], now: f64) -> Option<Out> {
    let mut seats = accounts
        .iter()
        .filter(|a| a.reachable && !a.signed_out && !a.off)
        .peekable();
    seats.peek()?;
    let mut soonest: Option<f64> = None;
    for seat in seats {
        if let Some(at) = seat.out_in(tool, pool, now)? {
            soonest = Some(soonest.map_or(at, |s| s.min(at)));
        }
    }
    Some(Out {
        pool: pool.to_string(),
        what: crate::words::delegate::pool_every_account_out().to_string(),
        resets_at: soonest,
    })
}

fn hit_pools(tool: Tool, accounts: &[PoolAccount], now: f64) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for hit in accounts.iter().flat_map(|a| &a.hits) {
        if hit.expires_at > now
            && hit.out.pool != tool.title()
            && !names
                .iter()
                .any(|n| super::quota::pool_matches(&hit.out.pool, n))
        {
            names.push(hit.out.pool.clone());
        }
    }
    names
}

pub fn all_out(tool: Tool, model: &str, accounts: &[PoolAccount], now: f64) -> Option<Out> {
    let pools = match super::quota::pool_name(tool, model) {
        Some(name) => vec![name.to_string()],
        None => hit_pools(tool, accounts, now),
    };
    pools
        .iter()
        .find_map(|pool| every_seat_out(tool, pool, accounts, now))
}

pub fn mark_all_out(
    reading: &mut Option<super::quota::Quota>,
    tool: Tool,
    accounts: &[PoolAccount],
    now: f64,
) {
    use super::quota::{pool_matches, Pool as Reading, Quota, Window};
    let mut names: Vec<String> = reading
        .iter()
        .flat_map(|q| &q.pools)
        .map(|p| p.name.clone())
        .collect();
    for name in hit_pools(tool, accounts, now) {
        if !names.iter().any(|n| pool_matches(&name, n)) {
            names.push(name);
        }
    }
    for name in names {
        let Some(out) = every_seat_out(tool, &name, accounts, now) else {
            continue;
        };
        let quota = reading.get_or_insert_with(|| Quota {
            fetched: now,
            signed_in: true,
            reached: None,
            pools: Vec::new(),
        });
        let index = quota
            .pools
            .iter()
            .position(|p| pool_matches(&name, &p.name))
            .unwrap_or_else(|| {
                quota.pools.push(Reading {
                    name: name.clone(),
                    windows: Vec::new(),
                });
                quota.pools.len() - 1
            });
        quota.pools[index].windows.push(Window {
            label: ALL_OUT_LABEL.to_string(),
            percent: 100.0,
            resets_at: out.resets_at,
            projected: false,
        });
        quota.fetched = quota.fetched.max(now);
    }
}

pub fn rank(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    caller: Option<&str>,
    base_room: bool,
    now: f64,
) -> Ranking {
    if let Some(out) = all_out(tool, model, accounts, now) {
        return Ranking {
            best: None,
            next_reset: out.resets_at,
            capped: false,
            only_off: false,
        };
    }
    let mut next_reset: Option<f64> = None;
    let mut skipped: Vec<String> = Vec::new();
    let mut capped = false;
    let mut off = 0usize;
    let mut ranked: Vec<(usize, &PoolAccount)> = Vec::new();
    for (order, account) in accounts.iter().enumerate() {
        if account.off {
            off += 1;
            skipped.push(crate::words::delegate::pool_off(&account.label));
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
    if capped && ranked.iter().all(|(_, account)| account.login_failed) {
        ranked.clear();
    }
    if let Some(caller) = caller {
        let another =
            |(_, account): &(usize, &PoolAccount)| account.id != caller && !account.login_failed;
        if ranked.iter().any(another) {
            ranked.retain(|(_, account)| account.id != caller);
        }
    }
    let waiting = ranked
        .iter()
        .any(|(_, account)| account.unread && !account.active);
    let class = |x: &PoolAccount| match x {
        x if x.login_failed => 4,
        _ if !waiting => 0,
        x if x.active => 2,
        x if x.unread => 1,
        x if x.used_for(tool, model).is_some() => 0,
        _ => 3,
    };
    let reset_of = |x: &PoolAccount| {
        x.resets_at
            .filter(|at| *at > now)
            .map_or(f64::MAX, |at| at - now)
    };
    ranked.sort_by(|(oa, a), (ob, b)| {
        class(a)
            .cmp(&class(b))
            .then(a.band(tool, model).cmp(&b.band(tool, model)))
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
                        crate::words::delegate::pool_all_off().to_string()
                    } else if ranking.capped {
                        crate::words::delegate::pool_all_busy().to_string()
                    } else {
                        crate::words::delegate::pool_none_has_room().to_string()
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
