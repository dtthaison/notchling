use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::PoolAccount;
use notchling_engine::delegate::quota_switch::ModelQuota;
use notchling_engine::limits::logic::Candidate;
use notchling_engine::limits::report::UsageReport;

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
    PoolAccount {
        id: row.id,
        label: row.label.to_string(),
        active: row.active,
        reachable: row.reachable && !row.signed_out,
        signed_out: row.signed_out,
        session: candidate.session,
        week: candidate.week,
        hits: row.hits,
        jobs: row.jobs,
        gemini_jobs: row.gemini_jobs,
        resets_at: row.report.and_then(next_reset),
        off: false,
    }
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
#[path = "delegate_pool_ops_tests.rs"]
mod tests;
