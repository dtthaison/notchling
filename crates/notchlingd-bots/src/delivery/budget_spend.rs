use notchling_work::bots::cost::{run_costs, CallSource, LedgerSource};
use notchling_work::bots::BotStore;
use notchling_work::delivery::budget::{week_start, Use};
use std::collections::HashSet;
use std::sync::Arc;

pub trait Spend: Send + Sync {
    fn uses(&self, project: &str, now: u64) -> Option<Vec<Use>>;
}

pub struct BotSpend {
    store: Arc<BotStore>,
    source: Arc<dyn CallSource>,
}

impl BotSpend {
    pub fn new(store: Arc<BotStore>, source: Arc<dyn CallSource>) -> BotSpend {
        BotSpend { store, source }
    }

    pub fn live(store: Arc<BotStore>, cost: Arc<notchling_engine::cost::CostService>) -> BotSpend {
        let now = Arc::new(|| crate::acting_ops::now_ms() as f64 / 1000.0);
        BotSpend::new(store, Arc::new(LedgerSource::new(cost, now)))
    }
}

impl Spend for BotSpend {
    fn uses(&self, project: &str, now: u64) -> Option<Vec<Use>> {
        let since = i64::try_from(week_start(now).saturating_mul(1000)).ok()?;
        let items: HashSet<String> = self
            .store
            .cost_items(Some(project), None)
            .ok()?
            .into_iter()
            .map(|item| item.id)
            .collect();
        let rows: Vec<_> = self
            .store
            .run_rows_since(since)
            .ok()?
            .into_iter()
            .filter(|row| row.item.as_deref().is_some_and(|id| items.contains(id)))
            .collect();
        if rows.is_empty() {
            return Some(Vec::new());
        }
        let (costs, complete) = run_costs(&self.store, self.source.as_ref(), &rows).ok()?;
        if !complete {
            return None;
        }
        Some(
            costs
                .iter()
                .map(|cost| Use {
                    at: u64::try_from(cost.started / 1000).unwrap_or_default(),
                    tokens: cost.tokens,
                    dollars: cost.units,
                })
                .collect(),
        )
    }
}

#[cfg(test)]
#[path = "budget_spend_tests.rs"]
mod tests;
