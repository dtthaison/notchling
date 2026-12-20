use super::{ProviderQuota, QuotaOps};
use notchling_engine::delegate::options::Tool;
use notchling_engine::limits::delegate_recheck::{self, Reading, Rechecked};

impl QuotaOps {
    pub(crate) fn active(&self, tool: Tool) -> Option<String> {
        self.source(tool)?.source.active_id()
    }

    pub(crate) fn recheck(&self, tool: Tool, now: f64) -> Option<(Option<f64>, Rechecked)> {
        let provider: std::sync::Arc<ProviderQuota> = self.source(tool)?;
        provider.source.sync_usage_now();
        let active = provider.source.active_id();
        let id = active.as_deref();
        let report = id.and_then(|id| provider.source.usage_report(id));
        let needs_login = id.is_some_and(|id| {
            provider
                .source
                .accounts()
                .iter()
                .any(|account| account.id == id && account.needs_login)
        });
        let reading = Reading {
            active: id,
            report: report.as_ref(),
            reached: id.is_some_and(|id| provider.source.quota_reached(id)),
            needs_login,
        };
        let done = delegate_recheck::recheck(&provider.quota, tool, &reading, now);
        Some((report.map(|r| r.fetched), done))
    }
}
