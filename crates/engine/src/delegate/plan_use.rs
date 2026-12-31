use super::deps::Deps;
use super::options::Tool;
use super::pool::Pool;
use super::record::PlanUse;
use super::role_models::chat_tool;
use std::sync::Arc;
use std::time::{Duration, Instant};

const READ_WITHIN: Duration = Duration::from_secs(1);

pub(super) struct Gauge {
    tool: Tool,
    pool: Option<Arc<dyn Pool>>,
    chats: bool,
}

impl Gauge {
    pub(super) fn of(tool: Tool, deps: &Deps) -> Gauge {
        Gauge {
            tool,
            pool: deps.pool.clone(),
            chats: chat_tool(deps) == Some(tool),
        }
    }

    pub(super) fn read(&self, model: &str, account: Option<&str>) -> Option<PlanUse> {
        let rows = self
            .pool
            .as_ref()?
            .accounts(self.tool, Instant::now() + READ_WITHIN);
        let row = match account {
            Some(name) => rows.iter().find(|row| row.id == name || row.label == name),
            None => rows.iter().find(|row| row.active),
        }?;
        let mut seen = row.plan_use(self.tool, model)?;
        seen.chat = self.chats && (row.active || row.asking);
        Some(seen)
    }
}

#[cfg(test)]
#[path = "plan_use_tests.rs"]
mod tests;
