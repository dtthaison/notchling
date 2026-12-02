use notchling_engine::limits::report::{BarKind, UsageReport};

use super::limit_ring::{claude_limits, Kind, Limit};
use crate::accounts::store::Snapshot;

const ALL_MODELS: &str = "Week";

#[derive(Clone, Debug, PartialEq)]
pub struct LaneLimits {
    pub limits: Vec<Limit>,
    pub plan: Option<String>,
    pub fetched: Option<f64>,
}

fn lane_account<'a>(s: &'a Snapshot, config_dir: &str) -> Option<(&'a str, Option<&'a str>)> {
    let lane = s.lanes.iter().find(|l| l.path == config_dir)?;
    let by_id = lane
        .account_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(|id| (id, s.claude.accounts.iter().find(|a| a.id == id)));
    let (id, account) = by_id.or_else(|| {
        s.claude
            .accounts
            .iter()
            .find(|a| a.lane.as_deref() == Some(lane.name.as_str()))
            .map(|a| (a.id.as_str(), Some(a)))
    })?;
    Some((id, account.and_then(|a| a.plan.as_deref())))
}

fn report_limits(report: &UsageReport) -> Vec<Limit> {
    report
        .bars()
        .map(|b| {
            let mut limit = Limit::from(b);
            if b.kind == BarKind::Week && b.label != ALL_MODELS {
                limit.kind = Kind::ModelWeek;
            }
            limit
        })
        .collect()
}

pub fn limits_for(s: &Snapshot, config_dir: &str) -> Option<LaneLimits> {
    let (id, plan) = lane_account(s, config_dir)?;
    let report = s.claude_usage.reports.get(id)?;
    let limits = report_limits(report);
    (!limits.is_empty()).then(|| LaneLimits {
        limits,
        plan: plan.map(str::to_owned),
        fetched: Some(report.fetched),
    })
}

pub fn active_limits(s: &Snapshot) -> Option<LaneLimits> {
    let id = s.claude.active.as_deref()?;
    let (limits, fetched) =
        if let Some(report) = s.claude_usage.reports.get(id).filter(|r| !r.is_empty()) {
            (report_limits(report), Some(report.fetched))
        } else {
            let watched = s
                .limits
                .claude_for(Some(id))
                .filter(|p| !p.windows.is_empty())?;
            (claude_limits(&watched.windows), watched.checked)
        };
    let plan = s
        .claude
        .accounts
        .iter()
        .find(|a| a.id == id)
        .and_then(|a| a.plan.clone());
    Some(LaneLimits {
        limits,
        plan,
        fetched,
    })
}

#[cfg(test)]
#[path = "lane_limits_tests.rs"]
mod tests;
