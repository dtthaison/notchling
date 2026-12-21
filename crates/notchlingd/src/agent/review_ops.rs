use crate::agent_endpoints::{bad, text};
use crate::late_emit::Events;
use crate::op_group::OpGroup;
use notchling_engine::tools::notchling_agent::list::ROW_PREFIX;
use notchling_events::field::{Count, Tool};
use notchling_events::kinds::agents::{AgentAutoReviewed, ReviewState};
use notchling_events::spec::Outcome;
use notchling_events::{Event, Ref};
use notchling_local_api::{bound_identity, ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

pub const USAGE: &str = "agent.reviewed takes {\"session\": the session id, \"tool\": the tool the call used, \"verdict\": \"allow\" | \"deny\" | \"ask\", \"model\"?: the reviewer model, \"reasonChars\"?: how long its reason was}";

fn own_session(named: &str) -> Result<String, ApiError> {
    let own = bound_identity()
        .filter(|who| who.verified)
        .and_then(|who| who.session)
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::Forbidden,
                notchling_locale::delegate::agent_review_own_session(),
            )
        })?;
    let bare = own.strip_prefix(ROW_PREFIX).unwrap_or(&own);
    if named != own && named != bare {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            notchling_locale::delegate::agent_review_own_session(),
        ));
    }
    Ok(own)
}

pub struct ReviewOps {
    events: Events,
}

impl ReviewOps {
    pub fn new(events: Events) -> ReviewOps {
        ReviewOps { events }
    }

    fn record(&self, args: &Value) -> Result<Value, ApiError> {
        let named = text(args, "session").ok_or_else(|| bad(USAGE))?;
        let session = own_session(&named)?;
        let tool = text(args, "tool").ok_or_else(|| bad(USAGE))?;
        let verdict = match text(args, "verdict").as_deref() {
            Some("allow") => ReviewState::Allow,
            Some("deny") => ReviewState::Deny,
            Some("ask") => ReviewState::Ask,
            _ => return Err(bad(USAGE)),
        };
        let model = text(args, "model").filter(|m| !m.is_empty());
        let unreached = text(args, "unreached").filter(|m| !m.is_empty());
        let chars = args.get("reasonChars").and_then(Value::as_u64).unwrap_or(0);
        let event = AgentAutoReviewed {
            session: Ref::new(&session),
            tool: Tool::new(&tool),
            verdict,
            model: model.as_deref().map(Ref::new),
            unreached: unreached.as_deref().map(Ref::new),
            reason_chars: Count(chars),
        };
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        self.events.push(Event::new(&event, Outcome::Info, at));
        Ok(json!({"recorded": true}))
    }
}

impl OpGroup for ReviewOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::AGENT_REVIEWED).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::AGENT_REVIEWED => self.record(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "review_ops_tests.rs"]
mod tests;
