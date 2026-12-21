use crate::bots_dispatch::BudgetGate;
use crate::delivery_train::Train;
use notchling_work::delivery::budget::{self, Admit, Budget, Origin, Use};
use notchling_work::github::Repo;
use std::sync::{Arc, Weak};

pub const CONFIG_TTL_SECS: u64 = 300;

pub fn waits(budget: &Budget, uses: Option<&[Use]>, now: u64) -> Option<u64> {
    if budget.limits_nothing() {
        return None;
    }
    let Some(uses) = uses else {
        return Some(now + CONFIG_TTL_SECS);
    };
    let standing = budget::standing(budget, uses, now);
    match budget::admit(&standing, Origin::Autonomous) {
        Admit::Wait(spent) => Some(spent.resets_at),
        Admit::Go | Admit::Warn(_) => None,
    }
}

pub fn spent_gate(train: Weak<Train>) -> BudgetGate {
    Arc::new(move |project: &str, _now_ms: i64| {
        let train = train.upgrade()?;
        let now = train.now();
        let unknown = Some(now + CONFIG_TTL_SECS);
        let Ok(repo) = Repo::parse(project) else {
            return unknown;
        };
        let Ok(budget) = train.budget_of(&repo) else {
            return unknown;
        };
        waits(&budget, train.spend(project).as_deref(), now)
    })
}

#[cfg(test)]
#[path = "budget_gate_tests.rs"]
mod tests;
