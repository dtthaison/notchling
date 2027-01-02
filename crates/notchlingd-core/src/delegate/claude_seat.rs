use crate::delegate_claude_cli::{
    done_args, limit_hit, started_args, target_of, ByRule, DID_NOT_RUN,
};
use crate::limits_ops::LimitsOps;
use notchling_engine::delegate::deps::{ClaudeTarget, Deps};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::role_models::Asked;
use notchling_local_api::wire::ops::{
    DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_DONE, DELEGATE_CLAUDE_STARTED,
};
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const NO_ACCOUNT_NAMED: &str = "The daemon named no Claude account.";
const LIMIT_REACHED: &str = "limit_reached";

pub type ClaudeCall = Arc<dyn Fn(&str, &Value) -> Result<Value, ApiError> + Send + Sync>;

pub fn call_of(limits: Arc<LimitsOps>) -> ClaudeCall {
    let caller = std::process::id();
    Arc::new(move |op, args| limits.claude_call(Some(caller), op, args))
}

pub fn masked_call_of(limits: Arc<LimitsOps>) -> ClaudeCall {
    let caller = std::process::id();
    Arc::new(move |op, args| limits.claude_call_masked(Some(caller), op, args))
}

#[derive(Debug, PartialEq)]
pub enum Unseated {
    Limit { resets_at: Option<f64>, why: String },
    Refused(String),
}

pub struct Seat {
    call: ClaudeCall,
    target: ClaudeTarget,
    closed: Arc<AtomicBool>,
    at_limit: Arc<AtomicBool>,
}

impl Seat {
    pub(crate) fn target(&self) -> &ClaudeTarget {
        &self.target
    }

    pub(crate) fn at_limit(&self) -> bool {
        self.at_limit.load(Ordering::SeqCst)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut failed = Outcome::new(Tool::Claude);
        failed.error = Some(DID_NOT_RUN.to_string());
        let _ = (self.call)(DELEGATE_CLAUDE_DONE, &done_args(&self.target, &failed));
    }
}

fn unseated(refused: &Value) -> Unseated {
    let text = |key: &str| {
        refused
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    if text("code") != LIMIT_REACHED {
        return Unseated::Refused(text("message"));
    }
    Unseated::Limit {
        resets_at: refused.get("resetsAt").and_then(Value::as_f64),
        why: text("message"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub model: Option<&'a str>,
    pub bot: bool,
    pub write: bool,
    pub told: &'a Asked,
}

pub fn claim(
    call: &ClaudeCall,
    deps: &mut Deps,
    timeout: Duration,
    ask: Ask<'_>,
) -> Result<Seat, Unseated> {
    let mut args = json!({"account": "auto", "timeout_secs": timeout.as_secs().max(1)});
    if let Some(model) = ask.model.filter(|model| !model.is_empty()) {
        args["model"] = json!(model);
    }
    if ask.bot {
        args["bot"] = json!(true);
    }
    if deps.new_choice {
        let rule = ByRule {
            told: ask.told.clone(),
            write: ask.write,
            chat: deps.caller_tool,
        };
        rule.tell(&mut args);
    } else if let Some(role) = &ask.told.role {
        args["role"] = json!(role);
    }
    let reply = call(DELEGATE_CLAUDE_ACCOUNT, &args).map_err(|e| Unseated::Refused(e.message))?;
    if let Some(refused) = reply.get("refused") {
        return Err(unseated(refused));
    }
    let Some(target) = target_of(&reply) else {
        return Err(Unseated::Refused(NO_ACCOUNT_NAMED.into()));
    };
    let closed = Arc::new(AtomicBool::new(false));
    let at_limit = Arc::new(AtomicBool::new(false));
    deps.claude_target = Some(target.clone());
    let started = call.clone();
    deps.claude_started = Some(Arc::new(move |target, pid| {
        started(DELEGATE_CLAUDE_STARTED, &started_args(target, pid)).is_ok()
    }));
    let (done, reported, full) = (call.clone(), closed.clone(), at_limit.clone());
    deps.claude_done = Some(Arc::new(move |target, outcome| {
        reported.store(true, Ordering::SeqCst);
        full.store(limit_hit(outcome), Ordering::SeqCst);
        let _ = done(DELEGATE_CLAUDE_DONE, &done_args(target, outcome));
    }));
    Ok(Seat {
        call: call.clone(),
        target,
        closed,
        at_limit,
    })
}

#[cfg(test)]
#[path = "claude_seat_tests.rs"]
mod tests;
