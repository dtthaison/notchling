use crate::contract::{self, Failure};
use notchling_engine::delegate::deps::ClaudeTarget;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::switches;
use notchling_local_api::wire::ops::{
    DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_DONE, DELEGATE_CLAUDE_STARTED,
};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub const KEY: &str = "delegateClaudeAccounts";
pub const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

const CALL: Duration = Duration::from_secs(60);
const DONE_CALL: Duration = Duration::from_secs(5);

pub(crate) fn wants_claude(args: &[String]) -> bool {
    args.first().and_then(|a| Tool::from_name(a)) == Some(Tool::Claude)
}

pub(crate) fn refusal_failure(reply: &Value) -> Option<Failure> {
    let refused = reply.get("refused")?;
    let text = |key: &str| {
        refused
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let code = text("code");
    let message = text("message");
    let ask = text("ask");
    let mut failure = Failure::new(
        contract::REFUSED,
        if code.is_empty() { "switch_off" } else { &code },
        message.clone(),
    );
    failure.human = Some(format!("{message} {ask}"));
    let mut ask = json!({
        "kind": "settings",
        "key": KEY,
        "text": ask,
    });
    if let Some(command) = refused.get("command").and_then(Value::as_str) {
        ask["command"] = json!(command);
        ask["key"] = json!(switches::key_of(Tool::Claude));
    }
    failure.ask = Some(ask);
    Some(failure)
}

pub(crate) fn target_of(reply: &Value) -> Option<ClaudeTarget> {
    let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_string);
    Some(ClaudeTarget {
        account: text("id")?,
        email: text("email")?,
        config_dir: text("configDir"),
        job: text("job")?,
    })
}

pub(crate) fn done_args(target: &ClaudeTarget, outcome: &Outcome) -> Value {
    let mut args = json!({
        "job": target.job,
        "ok": outcome.error.is_none(),
    });
    if let Some(model) = &outcome.model {
        args["model"] = json!(model);
    }
    if let Some(session) = &outcome.session {
        args["session"] = json!(session);
    }
    if let Some(tokens) = outcome.tokens {
        args["tokens"] = json!(tokens);
    }
    if let Some(cost) = outcome.cost_usd {
        args["cost_usd"] = json!(cost);
    }
    args
}

pub(crate) fn report_done(socket: &Path, target: &ClaudeTarget, outcome: &Outcome) {
    let Ok(mut client) = Client::connect_with_timeout(
        socket,
        ClientKind::Cli,
        env!("CARGO_PKG_VERSION"),
        DONE_CALL,
    ) else {
        return;
    };
    let _ = client.call(DELEGATE_CLAUDE_DONE, done_args(target, outcome));
}

pub(crate) fn started_args(target: &ClaudeTarget, pid: u32) -> Value {
    json!({"job": target.job, "pid": pid})
}

pub(crate) fn report_started(socket: &Path, target: &ClaudeTarget, pid: u32) -> bool {
    let Ok(mut client) = Client::connect_with_timeout(
        socket,
        ClientKind::Cli,
        env!("CARGO_PKG_VERSION"),
        DONE_CALL,
    ) else {
        return false;
    };
    client
        .call(DELEGATE_CLAUDE_STARTED, started_args(target, pid))
        .is_ok()
}

pub(crate) fn choose(
    socket: &Path,
    account: Option<&str>,
    config_dir: Option<&str>,
    timeout: Duration,
) -> Result<ClaudeTarget, Failure> {
    let mut client =
        Client::connect_with_timeout(socket, ClientKind::Cli, env!("CARGO_PKG_VERSION"), CALL)
            .map_err(|e| Failure::from_client(Some(DELEGATE_CLAUDE_ACCOUNT), e))?;
    let mut args = json!({"timeout_secs": timeout.as_secs().max(1)});
    if let Some(account) = account {
        args["account"] = json!(account);
    }
    if let Some(dir) = config_dir {
        args["config_dir"] = json!(dir);
    }
    let reply = client
        .call(DELEGATE_CLAUDE_ACCOUNT, args)
        .map_err(|e| Failure::from_client(Some(DELEGATE_CLAUDE_ACCOUNT), e))?;
    if let Some(failure) = refusal_failure(&reply) {
        return Err(failure);
    }
    target_of(&reply).ok_or_else(|| Failure::failed("The daemon named no Claude account."))
}

#[cfg(test)]
#[path = "delegate_claude_cli_tests.rs"]
mod tests;
