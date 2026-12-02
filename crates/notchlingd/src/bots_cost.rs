use std::sync::Arc;

use notchling_engine::bots::cost::{item_costs, mean_per_merged, CallSource, ItemCost, RunCost};
use notchling_engine::bots::trigger::civil_to_ms;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};

use crate::bots_ops::{bad, store_error, text_of, BotsOps};
use crate::op_group::OpGroup;
use crate::work_ops::same_org;

pub const ITEMS_MAX: usize = 200;
const UNIT: &str = "api_usd";
const COST_USAGE: &str =
    "bots.cost takes {\"project\": text?, \"since\": ms or YYYY-MM-DD?, \"merged\": bool?}";

pub struct BotsCost {
    bots: Arc<BotsOps>,
    source: Arc<dyn CallSource>,
}

impl BotsCost {
    pub fn new(bots: Arc<BotsOps>, source: Arc<dyn CallSource>) -> Arc<BotsCost> {
        Arc::new(BotsCost { bots, source })
    }

    fn work_cost(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let item = self.bots.item_of(caller, args)?;
        let found = self
            .bots
            .store
            .cost_item(&item.id)
            .map_err(store_error)?
            .ok_or_else(|| bad("There is no such item.").with_reason("no_item"))?;
        let (mut all, complete) =
            item_costs(&self.bots.store, self.source.as_ref(), &[found]).map_err(store_error)?;
        let cost = all.pop().ok_or_else(|| ApiError::internal("no cost"))?;
        Ok(json!({
            "id": cost.item, "project": cost.project, "state": cost.state, "merged": cost.merged,
            "unit": UNIT, "complete": complete,
            "runs": cost.runs.iter().map(run_json).collect::<Vec<_>>(),
            "sum": sum_json(&cost),
        }))
    }

    fn bots_cost(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = text_of(args, "project");
        if let Some(project) = project {
            self.bots.visible(caller, project)?;
        }
        let since = since_of(args)?;
        let only_merged = match args.get("merged") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(COST_USAGE)),
        };
        let org = self.bots.org_of(caller);
        let items: Vec<_> = self
            .bots
            .store
            .cost_items(project, since)
            .map_err(store_error)?
            .into_iter()
            .filter(|i| org.as_deref().is_none_or(|o| same_org(&i.organization, o)))
            .filter(|i| !only_merged || i.merged)
            .collect();
        let (costed, complete) =
            item_costs(&self.bots.store, self.source.as_ref(), &items).map_err(store_error)?;
        let mean = mean_per_merged(&costed);
        let total_units = costed.iter().fold(0.0, |a, i| a + i.units);
        let total_tokens: u64 = costed.iter().map(|i| i.tokens).sum();
        let truncated = costed.len() > ITEMS_MAX;
        let shown: Vec<Value> = costed
            .iter()
            .take(ITEMS_MAX)
            .map(|i| {
                json!({
                    "id": i.item, "project": i.project, "state": i.state, "merged": i.merged,
                    "runs": i.runs.len(), "tokens": i.tokens, "units": i.units,
                    "unpriced": i.unpriced,
                })
            })
            .collect();
        Ok(json!({
            "unit": UNIT, "complete": complete, "truncated": truncated,
            "items": shown,
            "total": {"items": costed.len(), "tokens": total_tokens, "units": total_units},
            "mergedMean": {
                "merged": mean.merged, "units": mean.units, "tokens": mean.tokens,
                "totalUnits": mean.total_units, "totalTokens": mean.total_tokens,
            },
        }))
    }
}

fn since_of(args: &Value) -> Result<Option<i64>, ApiError> {
    let bad_since = || bad("since is a time in milliseconds or a date as YYYY-MM-DD.");
    match args.get("since") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_i64().map(Some).ok_or_else(bad_since),
        Some(Value::String(text)) => {
            let text = text.trim();
            if let Ok(ms) = text.parse::<i64>() {
                return Ok(Some(ms));
            }
            let mut parts = text.splitn(3, '-');
            let mut next = |len: usize| {
                parts
                    .next()
                    .filter(|p| p.len() == len && p.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|p| p.parse::<i64>().ok())
            };
            match (next(4), next(2), next(2)) {
                (Some(y), Some(m @ 1..=12), Some(d @ 1..=31)) => {
                    Ok(Some(civil_to_ms(y, m, d, 0, 0, 0)))
                }
                _ => Err(bad_since()),
            }
        }
        Some(_) => Err(bad_since()),
    }
}

fn run_json(run: &RunCost) -> Value {
    json!({
        "run": run.run, "step": run.step, "tool": run.tool, "model": run.model,
        "startedMs": run.started, "endedMs": run.ended,
        "calls": run.calls, "tokens": run.tokens, "units": run.units,
        "unpriced": run.unpriced, "used": run.used, "source": run.source,
    })
}

fn sum_json(cost: &ItemCost) -> Value {
    json!({
        "runs": cost.runs.len(),
        "calls": cost.runs.iter().map(|r| r.calls).sum::<u64>(),
        "tokens": cost.tokens, "units": cost.units, "unpriced": cost.unpriced,
    })
}

impl OpGroup for BotsCost {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, ops::WORK_COST | ops::BOTS_COST).then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::WORK_COST => self.work_cost(caller, args),
            ops::BOTS_COST => self.bots_cost(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "bots_cost_tests.rs"]
mod tests;
