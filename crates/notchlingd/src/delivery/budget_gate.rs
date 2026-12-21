use crate::bots_dispatch::{BudgetGate, BudgetHold};
use crate::delivery_train::Train;
use notchling_work::delivery::budget::{self, Admit, Budget, Origin, Use};
use notchling_work::github::Repo;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

pub const CONFIG_TTL_SECS: u64 = 300;

pub fn waits(budget: &Budget, uses: Option<&[Use]>, now: u64) -> Option<BudgetHold> {
    if budget.limits_nothing() {
        return None;
    }
    let Some(uses) = uses else {
        return Some(BudgetHold::Unknown);
    };
    let standing = budget::standing(budget, uses, now);
    match budget::admit(&standing, Origin::Autonomous) {
        Admit::Wait(spent) => Some(BudgetHold::Spent(spent.resets_at)),
        Admit::Go | Admit::Warn(_) => None,
    }
}

pub fn spent_gate(train: Weak<Train>) -> BudgetGate {
    let known: Mutex<HashMap<String, (u64, Budget)>> = Mutex::new(HashMap::new());
    Arc::new(move |project: &str, _now_ms: i64| {
        let train = train.upgrade()?;
        let now = train.now();
        let repo = Repo::parse(project).ok()?;
        let cached = known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(project)
            .filter(|(at, _)| now.saturating_sub(*at) < CONFIG_TTL_SECS)
            .map(|(_, budget)| budget.clone());
        let budget = match cached {
            Some(budget) => budget,
            None => {
                let Ok(budget) = train.budget_of(&repo) else {
                    return Some(BudgetHold::Unknown);
                };
                known
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(project.to_string(), (now, budget.clone()));
                budget
            }
        };
        waits(&budget, train.spend(project).as_deref(), now)
    })
}

#[cfg(test)]
#[path = "budget_gate_tests.rs"]
mod tests;
