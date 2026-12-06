use crate::acting_ops::{bad, text_arg, ActingOps};
use crate::agent_runner::AgentHosts;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::Value;
use std::sync::Arc;

const NO_HOSTS: &str = "Notchling Agent can't run here.";

impl ActingOps {
    pub fn attach_agents(&self, agents: Arc<AgentHosts>) {
        let _ = self.agents.set(agents);
    }

    pub(crate) fn hosts(&self) -> Result<&Arc<AgentHosts>, ApiError> {
        self.agents
            .get()
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, NO_HOSTS))
    }

    pub(crate) fn agent_state(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_arg(args, "id")?;
        if !crate::outbox_ops::is_notchling_row(id) {
            return Err(bad("agent.state takes {\"id\": \"notchling:<id>\"}"));
        }
        Ok(self.hosts()?.state(id))
    }

    pub(crate) fn agent_trust(&self, args: &Value) -> Result<Value, ApiError> {
        let folder = args
            .get("folder")
            .and_then(Value::as_str)
            .filter(|f| f.starts_with('/') && !f.contains('\0'))
            .ok_or_else(|| bad("agent.trust takes {\"folder\": \"/path\"}"))?;
        let (home, _) = self
            .agent_home
            .as_ref()
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, NO_HOSTS))?;
        let done = notchling_agent::trust::trust(home, std::path::Path::new(folder))
            .map_err(|e| bad(e).with_reason("bad_value"))?;
        Ok(done.to_json())
    }
}

#[cfg(test)]
#[path = "agent_ops_tests.rs"]
mod tests;
