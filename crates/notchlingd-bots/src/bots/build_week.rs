use crate::bots_build_outside::STORE_UNREAD;
use crate::bots_build_ports::BuildFailure;
use notchling_work::bots::cost::{units_since, CallSource};
use notchling_work::bots::BotStore;
use std::sync::Arc;

pub const WEEK_MS: i64 = 7 * 24 * 3_600_000;

pub trait BotUsage: Send + Sync {
    fn share_of_week(&self, now_ms: i64) -> Result<f64, BuildFailure>;
}

pub struct NoUsage;

impl BotUsage for NoUsage {
    fn share_of_week(&self, _now_ms: i64) -> Result<f64, BuildFailure> {
        Ok(0.0)
    }
}

pub struct LedgerUsage {
    store: Arc<BotStore>,
    source: Arc<dyn CallSource>,
    week_total: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl LedgerUsage {
    pub fn new(
        store: Arc<BotStore>,
        source: Arc<dyn CallSource>,
        week_total: Arc<dyn Fn() -> f64 + Send + Sync>,
    ) -> LedgerUsage {
        LedgerUsage {
            store,
            source,
            week_total,
        }
    }
}

impl BotUsage for LedgerUsage {
    fn share_of_week(&self, now_ms: i64) -> Result<f64, BuildFailure> {
        let bots =
            units_since(&self.store, self.source.as_ref(), now_ms - WEEK_MS).map_err(|_| {
                BuildFailure {
                    reason: STORE_UNREAD,
                }
            })?;
        let total = (self.week_total)();
        if bots <= 0.0 || total <= 0.0 {
            return Ok(0.0);
        }
        Ok((bots / total).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
#[path = "build_week_tests.rs"]
mod tests;
