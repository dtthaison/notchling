use notchling_engine::bots::WorkItem;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct PlanCardInput {
    pub project: String,
    pub issue: u64,
    pub issue_sha: String,
    pub spec: serde_json::Value,
    pub outside: bool,
}

pub trait PlanCards: Send + Sync {
    fn open(&self, item: &WorkItem, plan: &PlanCardInput) -> Result<String, String>;
}

pub struct NoPlanCards;

impl PlanCards for NoPlanCards {
    fn open(&self, _item: &WorkItem, _plan: &PlanCardInput) -> Result<String, String> {
        Err("no card".to_string())
    }
}

#[derive(Default)]
pub struct FakePlanCards {
    opened: Mutex<Vec<(String, PlanCardInput)>>,
    fail: Mutex<bool>,
}

impl FakePlanCards {
    pub fn new() -> FakePlanCards {
        FakePlanCards::default()
    }

    pub fn failing(&self, on: bool) {
        *self.fail.lock().unwrap_or_else(|e| e.into_inner()) = on;
    }

    pub fn opened(&self) -> Vec<(String, PlanCardInput)> {
        self.opened
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl PlanCards for FakePlanCards {
    fn open(&self, item: &WorkItem, plan: &PlanCardInput) -> Result<String, String> {
        if *self.fail.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err("card refused".to_string());
        }
        let mut opened = self.opened.lock().unwrap_or_else(|e| e.into_inner());
        opened.push((item.id.clone(), plan.clone()));
        Ok(format!("card-{}", opened.len()))
    }
}
