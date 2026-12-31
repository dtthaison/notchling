use super::choice::Window;
use super::options::Tool;
use super::quota::{Out, Verdict};
use super::quota_switch::ModelQuota;
use crate::limits::logic::RESET_TIE;
use crate::limits::text::{clock, Zone};
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const FULL_AT: f64 = 85.0;
pub const BUSY_AT: f64 = 70.0;
pub const BOT_FIVE_HOUR_UNDER: f64 = 60.0;
pub const BOT_WEEK_UNDER: f64 = 70.0;
pub const GEMINI_JOBS: u32 = 2;
pub const UNNAMED: &str = "unnamed";
const BAND: f64 = 10.0;
const SPREAD: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caps {
    pub session: f64,
    pub week: f64,
    pub strict: bool,
}

impl Caps {
    pub const OWN: Caps = Caps {
        session: FULL_AT,
        week: FULL_AT,
        strict: false,
    };
    pub const BOTS: Caps = Caps {
        session: BOT_FIVE_HOUR_UNDER,
        week: BOT_WEEK_UNDER,
        strict: true,
    };

    pub fn leave_room(self, account: &PoolAccount, tool: Tool, model: &str) -> bool {
        let (session, week) = account.windows(tool, model);
        (!self.strict || session.or(week).is_some())
            && session.is_none_or(|used| used < self.session)
            && week.is_none_or(|used| used < self.week)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Asker<'a> {
    pub caller: Option<&'a str>,
    pub model: &'a str,
    pub caps: Caps,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelWeek {
    pub model: String,
    pub used: f64,
}

fn higher(session: Option<f64>, week: Option<f64>) -> Option<f64> {
    session.into_iter().chain(week).reduce(f64::max)
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_resets_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_resets_at: Option<f64>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_weeks: Vec<ModelWeek>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolUse {
    pub name: String,
    pub session: Option<f64>,
    pub week: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_resets_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_resets_at: Option<f64>,
}

impl PoolUse {
    fn used(&self) -> Option<f64> {
        higher(self.session, self.week)
    }
}

impl PoolAccount {
    pub fn unnamed(&self) -> bool {
        self.id == UNNAMED
    }

    pub fn used_for(&self, tool: Tool, model: &str) -> Option<f64> {
        let (session, week) = self.windows(tool, model);
        higher(session, week)
    }

    pub fn week_for(&self, model: &str) -> Option<f64> {
        let family = crate::cost_profile::model::family_named(model);
        self.model_weeks
            .iter()
            .filter(|own| family.is_none_or(|family| family == own.model))
            .map(|own| own.used)
            .chain(self.week)
            .reduce(f64::max)
    }

    fn windows(&self, tool: Tool, model: &str) -> (Option<f64>, Option<f64>) {
        match self.own_pool(tool, model) {
            Some(pool) => (pool.session, pool.week),
            None => (self.session, self.week_for(model)),
        }
    }

    fn own_pool(&self, tool: Tool, model: &str) -> Option<&PoolUse> {
        let wanted = (tool == Tool::Agy)
            .then(|| super::quota::pool_name(tool, model))
            .flatten()?;
        self.pools
            .iter()
            .find(|p| super::quota::pool_matches(wanted, &p.name))
            .filter(|p| p.used().is_some())
    }

    fn not_ready(&self, tool: Tool, model: &str) -> bool {
        let session = self
            .own_pool(tool, model)
            .map_or(self.session, |pool| pool.session);
        self.used_for(tool, model).is_none()
            || session.unwrap_or(0.0) + SPREAD * f64::from(self.jobs) >= BUSY_AT
    }

    pub(super) fn pool_of(&self, tool: Tool, model: &str) -> String {
        if let Some(pool) = self.own_pool(tool, model) {
            return pool.name.clone();
        }
        crate::cost_profile::model::family_named(model)
            .filter(|family| self.model_weeks.iter().any(|own| own.model == *family))
            .unwrap_or_default()
            .to_string()
    }

    fn both_windows(&self, tool: Tool, model: &str) -> [Option<Window>; 2] {
        let (session, week) = self.windows(tool, model);
        let (session_ends, week_ends) = match self.own_pool(tool, model) {
            Some(pool) => (pool.session_resets_at, pool.week_resets_at),
            None => (
                self.session_resets_at.or(self.resets_at),
                self.week_resets_at,
            ),
        };
        let window = |used: Option<f64>, resets_at: Option<f64>| {
            used.map(|used| Window {
                used,
                resets_at,
                worth: None,
            })
        };
        [window(session, session_ends), window(week, week_ends)]
    }

    fn most_jobs(&self, tool: Tool, model: &str) -> Option<u32> {
        let left = self.gemini_jobs_left(tool, model)?;
        Some(self.jobs + left)
    }

    fn gemini_jobs_left(&self, tool: Tool, model: &str) -> Option<u32> {
        (tool == Tool::Agy && model.to_ascii_lowercase().starts_with("gemini"))
            .then(|| GEMINI_JOBS.saturating_sub(self.gemini_jobs))
    }

    fn week_reset(&self, tool: Tool, model: &str, now: f64) -> Option<f64> {
        self.own_pool(tool, model)
            .map_or(self.week_resets_at, |pool| pool.week_resets_at)
            .filter(|at| *at > now)
    }

    pub(super) fn capped(&self, tool: Tool, model: &str) -> Option<String> {
        let used = self.used_for(tool, model);
        if self.gemini_jobs_left(tool, model) == Some(0) {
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
        higher(self.session, self.week)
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

    pub fn usage_text(&self, tool: Tool, model: &str) -> String {
        let text = self.limits_text(tool, model);
        if self.jobs == 0 {
            return text;
        }
        crate::words::delegate::pool_reason_jobs(&text, &self.jobs.to_string())
    }

    fn limits_text(&self, tool: Tool, model: &str) -> String {
        let percent = |v: f64| format!("{}", v.round() as i64);
        let who = self.label.as_str();
        match self.windows(tool, model) {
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
        .filter(|a| a.reachable && !a.signed_out && !a.login_failed && !a.off)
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

type Tier = (u8, Option<i64>);

struct Waiting<'a> {
    tier: Tier,
    reset: Option<f64>,
    next: Option<f64>,
    turn: usize,
    order: usize,
    account: &'a PoolAccount,
}

fn in_turns<'a>(mut queue: Vec<Waiting<'a>>, tool: Tool, model: &str) -> Vec<Waiting<'a>> {
    let soonest = |at: Option<f64>| at.unwrap_or(f64::MAX);
    queue.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then(soonest(a.reset).total_cmp(&soonest(b.reset)))
    });
    let mut head: Option<(Tier, f64)> = None;
    let mut turn = 0;
    for waiting in &mut queue {
        let own = soonest(waiting.reset);
        if head.is_none_or(|(tier, first)| tier != waiting.tier || own - first > RESET_TIE) {
            head = Some((waiting.tier, own));
            turn += 1;
        }
        waiting.turn = turn;
    }
    queue.sort_by(|a, b| {
        a.turn
            .cmp(&b.turn)
            .then(
                a.account
                    .band(tool, model)
                    .cmp(&b.account.band(tool, model)),
            )
            .then(soonest(a.next).total_cmp(&soonest(b.next)))
            .then(b.account.active.cmp(&a.account.active))
            .then(a.order.cmp(&b.order))
    });
    queue
}

fn why_taken(
    first: &Waiting<'_>,
    queue: &[Waiting<'_>],
    (tool, model): (Tool, &str),
    now: f64,
) -> String {
    let usage = first.account.usage_text(tool, model);
    let by_reset = queue
        .iter()
        .any(|other| other.tier == first.tier && other.turn != first.turn);
    match first.reset.filter(|_| by_reset) {
        Some(at) => crate::words::delegate::pool_reason_week(&usage, &clock(at, now, Zone::LOCAL)),
        None => usage,
    }
}

#[path = "pool_choice.rs"]
mod by_choice;

pub fn rank_main_last(tool: Tool, accounts: &[PoolAccount], asker: Asker<'_>, now: f64) -> Ranking {
    if super::role_models::new_choice_is_on() {
        return by_choice::rank(tool, accounts, asker, now);
    }
    main_last(tool, accounts, asker, true, now)
}

fn main_last(
    tool: Tool,
    accounts: &[PoolAccount],
    asker: Asker<'_>,
    base_room: bool,
    now: f64,
) -> Ranking {
    let others: Vec<PoolAccount> = accounts
        .iter()
        .filter(|a| !a.active && asker.caller != Some(a.id.as_str()))
        .cloned()
        .collect();
    let first = rank_within(tool, &others, asker, true, now);
    if first.best.is_some() {
        return first;
    }
    rank_within(tool, accounts, asker, base_room, now)
}

pub(super) fn next_login(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    base_room: bool,
    now: f64,
) -> Option<String> {
    let best = suggestion(tool, model, accounts, base_room, now).best?;
    Some(best.id)
}

fn suggestion(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    base_room: bool,
    now: f64,
) -> Ranking {
    if !super::target::of(tool).uses_seats() {
        let asker = Asker {
            caller: accounts.iter().find(|a| a.asking).map(|a| a.id.as_str()),
            model,
            caps: Caps::OWN,
        };
        return main_last(tool, accounts, asker, base_room, now);
    }
    let mut ranking = rank(tool, model, accounts, None, base_room, now);
    let active: Vec<PoolAccount> = accounts.iter().filter(|a| a.active).cloned().collect();
    if let Some(stays) = rank(tool, model, &active, None, base_room, now).best {
        let skipped = ranking.best.map(|best| best.skipped).unwrap_or_default();
        ranking.best = Some(Seat { skipped, ..stays });
    }
    ranking
}

pub fn rank(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    caller: Option<&str>,
    base_room: bool,
    now: f64,
) -> Ranking {
    let asker = Asker {
        caller,
        model,
        caps: Caps::OWN,
    };
    rank_within(tool, accounts, asker, base_room, now)
}

fn rank_within(
    tool: Tool,
    accounts: &[PoolAccount],
    asker: Asker<'_>,
    base_room: bool,
    now: f64,
) -> Ranking {
    let Asker {
        caller,
        model,
        caps,
    } = asker;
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
        if !account.reachable
            || account.signed_out
            || account.login_failed
            || (account.active && !base_room)
        {
            continue;
        }
        if let Some(until) = account.blocked_until(tool, model, now) {
            next_reset = Some(next_reset.map_or(until, |at| at.min(until)));
            continue;
        }
        if !caps.leave_room(account, tool, model) {
            continue;
        }
        if let Some(why) = account.capped(tool, model) {
            skipped.push(why);
            capped = true;
            continue;
        }
        ranked.push((order, account));
    }
    if let Some(caller) = caller {
        if ranked.iter().any(|(_, account)| account.id != caller) {
            ranked.retain(|(_, account)| account.id != caller);
        }
    }
    let waiting = ranked
        .iter()
        .any(|(_, account)| account.unread && !account.active);
    let class = |x: &PoolAccount| match x {
        _ if !waiting => 0,
        x if x.active => 2,
        x if x.unread => 1,
        x if x.used_for(tool, model).is_some() => 0,
        _ => 3,
    };
    let queue = in_turns(
        ranked
            .into_iter()
            .map(|(order, account)| Waiting {
                tier: (
                    class(account),
                    account
                        .not_ready(tool, model)
                        .then(|| account.band(tool, model)),
                ),
                reset: account.week_reset(tool, model, now),
                next: account.resets_at.filter(|at| *at > now),
                turn: 0,
                order,
                account,
            })
            .collect(),
        tool,
        model,
    );
    let best = queue.first().map(|first| Seat {
        id: first.account.id.clone(),
        label: first.account.label.clone(),
        active: first.account.active,
        reason: why_taken(first, &queue, (tool, model), now),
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
    let ranking = suggestion(tool, model, accounts, base_room, now);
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
#[path = "pool_reset_tests.rs"]
mod reset_tests;

#[cfg(test)]
#[path = "pool_room_tests.rs"]
mod room_tests;

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;
