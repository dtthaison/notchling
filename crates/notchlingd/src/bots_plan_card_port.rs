use notchling_engine::bots::WorkItem;

pub trait PlanCards: Send + Sync {
    fn open(&self, item: &WorkItem, plan: &PlanCardInput) -> Result<String, String>;
}

#[derive(Clone, Debug)]
pub struct PlanCardInput {
    pub project: String,
    pub issue: u64,
    pub issue_sha: String,
    pub spec: serde_json::Value,
    pub outside: bool,
}
