use super::options::Tool;
use super::quota::{Out, Verdict};
use super::quota_switch::ModelQuota;
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const FULL_AT: f64 = 85.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
}

impl PoolAccount {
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
}

pub fn settle(
    tool: Tool,
    model: &str,
    accounts: &[PoolAccount],
    base: Verdict,
    now: f64,
) -> (Verdict, Option<Seat>) {
    let base_room = base == Verdict::Room;
    let mut next_reset: Option<f64> = None;
    let mut ranked: Vec<(usize, &PoolAccount)> = Vec::new();
    for (order, account) in accounts.iter().enumerate() {
        if !account.reachable || account.signed_out || (account.active && !base_room) {
            continue;
        }
        if let Some(until) = account.blocked_until(tool, model, now) {
            next_reset = Some(next_reset.map_or(until, |at| at.min(until)));
            continue;
        }
        if account.used().is_some_and(|used| used >= FULL_AT) {
            continue;
        }
        ranked.push((order, account));
    }
    ranked.sort_by(|(oa, a), (ob, b)| {
        let rank = |x: &PoolAccount| x.used().unwrap_or(f64::MAX);
        rank(a)
            .total_cmp(&rank(b))
            .then(b.active.cmp(&a.active))
            .then(oa.cmp(ob))
    });
    match ranked.first() {
        Some((_, best)) => (
            Verdict::Room,
            Some(Seat {
                id: best.id.clone(),
                label: best.label.clone(),
                active: best.active,
                reason: best.usage_text(),
            }),
        ),
        None => match base {
            Verdict::Room => (
                Verdict::Out(Out {
                    pool: tool.title().to_string(),
                    what: notchling_locale::delegate::pool_none_has_room().to_string(),
                    resets_at: next_reset,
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
