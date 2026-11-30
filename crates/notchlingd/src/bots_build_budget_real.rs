use crate::bots_build_ports::{Budget, BudgetRequest, BudgetResult, BuildFailure};
use crate::bots_ports::LimitsGate;
use std::sync::Arc;

pub struct RealBudget {
    limits: Arc<dyn LimitsGate>,
}

impl RealBudget {
    pub fn new(limits: Arc<dyn LimitsGate>) -> RealBudget {
        RealBudget { limits }
    }
}

fn share(percent: Option<f64>) -> f64 {
    (percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)
}

impl Budget for RealBudget {
    fn budget(&self, request: BudgetRequest) -> Result<BudgetResult, BuildFailure> {
        let Some(reading) = self.limits.reading(&request.pick.tool) else {
            return Err(BuildFailure {
                reason: "unreadable",
            });
        };
        if !reading.usable {
            return Ok(BudgetResult {
                five_hour_share: 1.0,
                week_share: 1.0,
                bot_week_share: 0.0,
                resets_at: None,
            });
        }
        Ok(BudgetResult {
            five_hour_share: share(reading.five_hour),
            week_share: share(reading.weekly),
            bot_week_share: 0.0,
            resets_at: None,
        })
    }
}

#[cfg(test)]
#[path = "bots_build_budget_real_tests.rs"]
mod tests;
