use crate::bots_build_ports::{Budget, BudgetRequest, BudgetResult, BuildFailure};
use crate::bots_build_week::{BotUsage, NoUsage};
use crate::bots_ports::LimitsGate;
use notchling_engine::bots::budget::{BOT_WEEK_STOP, START_FIVE_HOUR, START_WEEK};
use std::sync::Arc;

pub struct RealBudget {
    limits: Arc<dyn LimitsGate>,
    usage: Arc<dyn BotUsage>,
}

impl RealBudget {
    pub fn new(limits: Arc<dyn LimitsGate>) -> RealBudget {
        RealBudget::with_usage(limits, Arc::new(NoUsage))
    }

    pub fn with_usage(limits: Arc<dyn LimitsGate>, usage: Arc<dyn BotUsage>) -> RealBudget {
        RealBudget { limits, usage }
    }
}

fn share(percent: Option<f64>) -> f64 {
    (percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)
}

fn millis(seconds: Option<f64>) -> Option<i64> {
    seconds
        .filter(|s| s.is_finite() && *s > 0.0)
        .map(|s| (s * 1000.0) as i64)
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
                resets_at: millis(reading.five_hour_resets_at.or(reading.weekly_resets_at)),
            });
        }
        let five_hour_share = share(reading.five_hour);
        let week_share = share(reading.weekly);
        let bot_week_share = week_share * self.usage.share_of_week(request.now_ms)?;
        let weekly_hold = week_share >= START_WEEK || bot_week_share >= BOT_WEEK_STOP;
        let resets_at = if weekly_hold {
            millis(reading.weekly_resets_at)
        } else if five_hour_share >= START_FIVE_HOUR {
            millis(reading.five_hour_resets_at)
        } else {
            None
        };
        Ok(BudgetResult {
            five_hour_share,
            week_share,
            bot_week_share,
            resets_at,
        })
    }
}

#[cfg(test)]
#[path = "bots_build_budget_real_tests.rs"]
mod tests;
