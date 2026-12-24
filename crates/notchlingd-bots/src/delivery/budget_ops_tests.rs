use super::DeliveryBudgetOps;
use crate::consent_testkit::agent_caller;
use crate::delivery_budget_spend::Spend;
use crate::delivery_facts::Stores;
use crate::delivery_train::rig_tests::{pull, rig, NOW};
use crate::op_group::OpGroup;
use notchling_engine::delegate::record::Delegation;
use notchling_local_api::{ops, OpSpec};
use notchling_work::delivery::budget::Use;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::train::history::Event;
use notchling_work::github::Repo;
use serde_json::json;
use std::sync::Arc;

struct Spent(Option<Vec<Use>>);

impl Spend for Spent {
    fn uses(&self, _project: &str, _now: u64) -> Option<Vec<Use>> {
        self.0.clone()
    }
}

struct Fixed(Arc<Spent>);

impl Stores for Fixed {
    fn now(&self) -> u64 {
        NOW
    }
    fn records(&self) -> Vec<Delegation> {
        Vec::new()
    }
    fn events(&self, _project: &str) -> Option<Vec<Event>> {
        Some(Vec::new())
    }
    fn reverts_armed(
        &self,
        _project: &str,
        _: &notchling_work::delivery::config::Config,
        _events: &[Event],
    ) -> bool {
        false
    }
    fn beta_ahead(&self, _feed: &str) -> Option<bool> {
        None
    }
    fn issues_verified(&self, _repo: &Repo, _pull: u64, _config: &Config) -> bool {
        false
    }
    fn spend(&self, project: &str, now: u64) -> Option<Vec<Use>> {
        self.0.uses(project, now)
    }
}

fn with_budget(rig: &crate::delivery_train::rig_tests::Rig, daily: u64) {
    let mut text: serde_json::Value =
        serde_json::from_str(&crate::delivery_train::rig_tests::config_text(1)).unwrap();
    text["budget"] = json!({"dailyTokens": daily});
    *rig.source.config.lock().unwrap() = Some(text.to_string());
}

fn read(rig: &crate::delivery_train::rig_tests::Rig) -> serde_json::Value {
    DeliveryBudgetOps::new(rig.train.clone())
        .call(
            &agent_caller(),
            ops::DELIVERY_BUDGET_GET,
            &json!({"project": "octo/hello"}),
        )
        .expect("budget")
}

#[test]
fn an_agent_may_read_the_budget() {
    let rig = rig("budget-op-tier", vec![pull(1)], 3);
    let group = DeliveryBudgetOps::new(rig.train.clone());
    assert_eq!(
        group.spec(ops::DELIVERY_BUDGET_GET),
        Some(OpSpec::AGENT_READ)
    );
}

#[test]
fn a_project_with_no_budget_is_not_limited() {
    let rig = rig("budget-op-none", vec![pull(1)], 3);
    let reply = read(&rig);
    assert_eq!(reply["limited"], false);
    assert_eq!(reply["held"], false);
    assert!(reply["spent"].is_null());
}

#[test]
fn a_spent_budget_says_so_and_names_the_reset() {
    let rig = rig("budget-op-spent", vec![pull(1)], 3);
    with_budget(&rig, 500);
    let used = vec![Use {
        at: NOW - 5,
        tokens: 600,
        dollars: 0.0,
    }];
    rig.train
        .link_stores(Arc::new(Fixed(Arc::new(Spent(Some(used))))));
    let reply = read(&rig);
    assert_eq!(reply["limited"], true);
    assert_eq!(reply["held"], true);
    assert_eq!(reply["autonomousWaits"], true);
    assert_eq!(reply["manualWarns"], true);
    assert_eq!(reply["totals"]["dayTokens"], 600);
    assert_eq!(reply["spent"]["limits"][0], "dailyTokens");
    assert!(reply["spent"]["resetsAt"].as_u64().unwrap() > NOW);
}

#[test]
fn spend_that_cannot_be_read_holds_a_limited_project() {
    let rig = rig("budget-op-unread", vec![pull(1)], 3);
    with_budget(&rig, 500);
    rig.train
        .link_stores(Arc::new(Fixed(Arc::new(Spent(None)))));
    let reply = read(&rig);
    assert_eq!(reply["readable"], false);
    assert_eq!(reply["held"], true);
}
