use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{ModelWeek, PoolAccount, PoolUse};
use notchling_engine::delegate::quota_switch::ModelQuota;
use notchling_engine::limits::logic::{watched_bars, Candidate};
use notchling_engine::limits::report::{BarKind, UsageReport};

pub(crate) struct Row<'a> {
    pub id: String,
    pub label: &'a str,
    pub active: bool,
    pub reachable: bool,
    pub signed_out: bool,
    pub report: Option<&'a UsageReport>,
    pub hits: Vec<ModelQuota>,
    pub jobs: u32,
    pub gemini_jobs: u32,
}

pub(crate) fn account(row: Row<'_>) -> PoolAccount {
    let candidate = Candidate::from_report(&row.id, row.report, None, row.signed_out);
    let pools = row
        .report
        .map(|report| pools_of(&row.id, report, row.signed_out))
        .unwrap_or_default();
    PoolAccount {
        pools,
        id: row.id,
        label: row.label.to_string(),
        active: row.active,
        reachable: row.reachable && !row.signed_out,
        signed_out: row.signed_out,
        session: candidate.session,
        week: row.report.and_then(|report| shared_week(report, None)),
        model_weeks: row.report.map(model_weeks).unwrap_or_default(),
        hits: row.hits,
        jobs: row.jobs,
        gemini_jobs: row.gemini_jobs,
        resets_at: row.report.and_then(next_reset),
        week_resets_at: row
            .report
            .and_then(|report| overall_week_reset(report, None)),
        session_resets_at: row.report.and_then(|report| session_reset(report, None)),
        off: false,
        held: false,
        unread: false,
        login_failed: false,
        asking: false,
        read_at: row.report.map(|report| report.fetched),
    }
}

pub(crate) fn pools_of(id: &str, report: &UsageReport, signed_out: bool) -> Vec<PoolUse> {
    if report.groups.len() < 2 {
        return Vec::new();
    }
    report
        .groups
        .iter()
        .filter_map(|group| group.name.as_deref())
        .map(|name| {
            let own = Candidate::from_report(id, Some(report), Some(name), signed_out);
            PoolUse {
                name: name.to_string(),
                session: own.session,
                week: shared_week(report, Some(name)),
                week_resets_at: overall_week_reset(report, Some(name)),
                session_resets_at: session_reset(report, Some(name)),
            }
        })
        .collect()
}

fn shared_week(report: &UsageReport, group: Option<&str>) -> Option<f64> {
    watched_bars(report, group)
        .into_iter()
        .filter(|(_, bar)| bar.kind == BarKind::Week && bar.own_model().is_none())
        .map(|(_, bar)| bar.percent)
        .reduce(f64::max)
}

fn model_weeks(report: &UsageReport) -> Vec<ModelWeek> {
    report
        .bars()
        .filter_map(|bar| {
            Some(ModelWeek {
                model: bar.own_model()?.to_string(),
                used: bar.percent,
            })
        })
        .collect()
}

fn overall_week_reset<'a>(report: &'a UsageReport, group: Option<&'a str>) -> Option<f64> {
    let group = group.or_else(|| report.groups.first()?.name.as_deref());
    watched_bars(report, group)
        .into_iter()
        .filter(|(_, bar)| bar.is_overall_week())
        .filter_map(|(_, bar)| bar.resets_at)
        .min_by(f64::total_cmp)
}

fn session_reset<'a>(report: &'a UsageReport, group: Option<&'a str>) -> Option<f64> {
    let group = group.or_else(|| report.groups.first()?.name.as_deref());
    watched_bars(report, group)
        .into_iter()
        .filter(|(_, bar)| bar.kind == BarKind::Session)
        .filter_map(|(_, bar)| bar.resets_at)
        .min_by(f64::total_cmp)
}

fn next_reset(report: &UsageReport) -> Option<f64> {
    report
        .bars()
        .filter_map(|bar| bar.resets_at)
        .min_by(f64::total_cmp)
}

pub(crate) fn wants(args: &serde_json::Value) -> bool {
    args.get("pool").and_then(serde_json::Value::as_bool) == Some(true)
}

pub(crate) fn tool_of(args: &serde_json::Value) -> Option<Tool> {
    args.get("tool")
        .and_then(serde_json::Value::as_str)
        .and_then(Tool::from_name)
}

#[cfg(test)]
#[path = "pool_ops_tests.rs"]
mod tests;
