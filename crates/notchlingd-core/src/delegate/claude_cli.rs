use crate::contract::{self, Failure};
use crate::delegate_agent_view::from_session;
use crate::delegate_claude_late::{self as claude_late, Late};
use notchling_engine::delegate::deps::ClaudeTarget;
use notchling_engine::delegate::options::{Parsed, Tool, BOT_VARIABLE};
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::quota;
use notchling_engine::delegate::role_models::NEW_CHOICE;
use notchling_engine::delegate::switches;
use notchling_local_api::wire::ops::{
    DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_DONE, DELEGATE_CLAUDE_STARTED,
};
use notchling_local_api::{Client, ClientError, ClientKind};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const KEY: &str = "delegateClaudeAccounts";
pub const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

pub(crate) const DID_NOT_RUN: &str = "The job did not run.";
const CALL: Duration = Duration::from_secs(60);
const DONE_CALL: Duration = Duration::from_secs(5);
const STARTED_WITHIN: Duration = Duration::from_secs(30);
const DONE_WITHIN: Duration = Duration::from_secs(10);
const TRY_AGAIN: Duration = Duration::from_millis(500);
const MAX_ERROR: usize = 2000;
pub(crate) const MAX_TRIES: usize = 3;
pub(crate) const MIN_RETRY_SECS: u64 = 5;

pub(crate) fn limit_hit(outcome: &Outcome) -> bool {
    outcome
        .error
        .as_deref()
        .is_some_and(|error| quota::detect(error).is_some())
        && only_a_refusal(&outcome.reply)
}

fn only_a_refusal(reply: &str) -> bool {
    let mut lines = reply.lines().map(str::trim).filter(|l| !l.is_empty());
    match (lines.next(), lines.next()) {
        (None, _) => true,
        (Some(line), None) => quota::detect(line).is_some(),
        _ => false,
    }
}

pub(crate) fn is_auto(account: Option<&str>) -> bool {
    notchling_engine::delegate::claude_account::Request::parse(account)
        == notchling_engine::delegate::claude_account::Request::Auto
}

pub(crate) fn retry_args(base: &[String], remaining: Duration) -> Vec<String> {
    let mut args = base.to_vec();
    if let Some(at) = args.iter().position(|a| a == "--timeout") {
        if let Some(value) = args.get_mut(at + 1) {
            *value = remaining.as_secs().max(1).to_string();
        }
    }
    args
}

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
    failure.resets_at = refused.get("resetsAt").and_then(Value::as_f64);
    failure.waiting_since = refused.get("waitingSince").and_then(Value::as_i64);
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
        masked: reply.get("masked").and_then(Value::as_bool) == Some(true),
        config_dir: text("configDir"),
        job: text("job")?,
        reason: text("reason"),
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
    if let Some(error) = &outcome.error {
        args["error"] = json!(error.chars().take(MAX_ERROR).collect::<String>());
    }
    if outcome.stderr_only {
        args["stderr"] = json!(true);
    }
    args
}

fn told(socket: &Path, op: &str, args: Value) -> Result<(), ClientError> {
    Client::connect_with_timeout(
        socket,
        ClientKind::Cli,
        env!("CARGO_PKG_VERSION"),
        DONE_CALL,
    )?
    .call(op, args)
    .map(|_| ())
}

pub(crate) fn report_done(
    socket: &Path,
    data_dir: &Path,
    target: &ClaudeTarget,
    outcome: &Outcome,
    stop: &AtomicBool,
) {
    report_done_within(DONE_WITHIN, socket, data_dir, target, outcome, stop);
}

fn report_done_within(
    within: Duration,
    socket: &Path,
    data_dir: &Path,
    target: &ClaudeTarget,
    outcome: &Outcome,
    stop: &AtomicBool,
) {
    let args = done_args(target, outcome);
    let tell = || told(socket, DELEGATE_CLAUDE_DONE, args.clone());
    match tell() {
        Ok(()) | Err(ClientError::Api(_)) => return,
        Err(_) => {}
    }
    let late = Late {
        at: seconds_now(),
        args: args.clone(),
    };
    let saved = claude_late::save(data_dir, &late).is_ok();
    if until_heard(within, stop, tell) && saved {
        claude_late::forget(data_dir, &target.job);
    }
}

fn seconds_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

pub(crate) fn started_args(target: &ClaudeTarget, pid: u32) -> Value {
    json!({"job": target.job, "pid": pid})
}

pub(crate) fn report_started(
    socket: &Path,
    target: &ClaudeTarget,
    pid: u32,
    stop: &AtomicBool,
) -> bool {
    until_heard(STARTED_WITHIN, stop, || {
        told(socket, DELEGATE_CLAUDE_STARTED, started_args(target, pid))
    })
}

fn until_heard(
    within: Duration,
    stop: &AtomicBool,
    mut tell: impl FnMut() -> Result<(), ClientError>,
) -> bool {
    let end = Instant::now() + within;
    loop {
        match tell() {
            Ok(()) => return true,
            Err(ClientError::Api(_)) => return false,
            Err(_) if stop.load(Ordering::SeqCst) || Instant::now() >= end => return false,
            Err(_) => std::thread::sleep(TRY_AGAIN),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    pub config_dir: Option<String>,
    pub model: Option<String>,
    pub bot: bool,
    pub choice: Option<ByRule>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ByRule {
    pub role: Option<String>,
    pub write: bool,
    pub urgent: bool,
    pub waiting_since: Option<f64>,
    pub chat: Option<Tool>,
}

impl ByRule {
    pub(crate) fn of(parsed: &Parsed, chat: Option<Tool>) -> ByRule {
        ByRule {
            role: parsed.role.clone(),
            write: parsed.options.write,
            urgent: parsed.urgent,
            waiting_since: parsed.waiting_since,
            chat,
        }
    }

    pub(crate) fn tell(&self, args: &mut Value) {
        args["choice"] = json!(NEW_CHOICE);
        args["write"] = json!(self.write);
        args["urgent"] = json!(self.urgent);
        if let Some(role) = &self.role {
            args["role"] = json!(role);
        }
        if let Some(since) = self.waiting_since {
            args["waiting_since"] = json!(since);
        }
        if let Some(chat) = self.chat {
            args["chat"] = json!(chat.raw());
        }
    }
}

impl Asked {
    pub(crate) fn new(model: Option<String>, get: &dyn Fn(&str) -> Option<String>) -> Asked {
        Asked {
            config_dir: get(CONFIG_DIR),
            model,
            bot: get(BOT_VARIABLE).is_some_and(|set| !set.is_empty()),
            choice: None,
        }
    }
}

fn claim_args(account: Option<&str>, asked: &Asked, timeout: Duration) -> Value {
    let mut args = json!({"timeout_secs": timeout.as_secs().max(1)});
    if let Some(account) = account {
        args["account"] = json!(account);
    }
    if let Some(dir) = &asked.config_dir {
        args["config_dir"] = json!(dir);
    }
    if let Some(model) = &asked.model {
        args["model"] = json!(model);
    }
    if asked.bot {
        args["bot"] = json!(true);
    }
    if let Some(rule) = &asked.choice {
        rule.tell(&mut args);
    }
    args
}

pub(crate) fn choose(
    socket: &Path,
    account: Option<&str>,
    asked: &Asked,
    timeout: Duration,
) -> Result<ClaudeTarget, Failure> {
    let mut client =
        Client::connect_with_timeout(socket, ClientKind::Cli, env!("CARGO_PKG_VERSION"), CALL)
            .map_err(|e| Failure::from_client(Some(DELEGATE_CLAUDE_ACCOUNT), e))?;
    let args = claim_args(account, asked, timeout);
    let reply = client
        .call(DELEGATE_CLAUDE_ACCOUNT, from_session(args))
        .map_err(|e| Failure::from_client(Some(DELEGATE_CLAUDE_ACCOUNT), e))?;
    if let Some(failure) = refusal_failure(&reply) {
        return Err(failure);
    }
    target_of(&reply).ok_or_else(|| Failure::failed("The daemon named no Claude account."))
}

#[cfg(test)]
#[path = "claude_cli_tests.rs"]
mod tests;
