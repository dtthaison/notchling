use notchling_work::bots::WorkItem;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct PlanCardInput {
    pub project: String,
    pub issue: u64,
    pub issue_sha: String,
    pub spec: serde_json::Value,
    pub outside: bool,
}

impl PlanCardInput {
    pub fn of_item(item: &WorkItem) -> Option<PlanCardInput> {
        let spec: serde_json::Value = serde_json::from_str(item.spec.as_deref()?).ok()?;
        Some(PlanCardInput {
            project: item.project.clone(),
            issue: u64::try_from(item.issue?).ok()?,
            issue_sha: item.pinned_sha.clone()?,
            outside: spec["outside"].as_bool().unwrap_or(true),
            spec,
        })
    }
}

pub trait PlanCards: Send + Sync {
    fn open(&self, item: &WorkItem, plan: &PlanCardInput) -> Result<String, String>;

    fn reopen(&self, item: &WorkItem) -> Result<String, String> {
        let input = PlanCardInput::of_item(item).ok_or_else(|| "That plan is gone.".to_string())?;
        self.open(item, &input)
    }

    fn withdraw(&self, _item: &str) {}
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
    taken: Mutex<Vec<String>>,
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

    pub fn taken(&self) -> Vec<String> {
        self.taken.lock().unwrap_or_else(|e| e.into_inner()).clone()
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

    fn withdraw(&self, item: &str) {
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        taken.push(item.to_string());
    }
}
