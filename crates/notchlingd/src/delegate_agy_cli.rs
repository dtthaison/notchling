use crate::contract::{self, Failure};
use notchling_engine::delegate::agy_trust::Files;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CALL: Duration = Duration::from_secs(30);
const DONE_CALL: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgyTarget {
    pub id: String,
    pub email: String,
    pub home: PathBuf,
}

pub(crate) fn wants_agy(args: &[String]) -> bool {
    args.first().and_then(|a| Tool::from_name(a)) == Some(Tool::Agy)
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
    Some(Failure::new(
        contract::REFUSED,
        if code.is_empty() { "refused" } else { &code },
        text("message"),
    ))
}

pub(crate) fn target_of(reply: &Value) -> Result<Option<AgyTarget>, Failure> {
    if let Some(failure) = refusal_failure(reply) {
        return Err(failure);
    }
    if reply.get("active").and_then(Value::as_bool) == Some(true) {
        return Ok(None);
    }
    let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_string);
    match (text("id"), text("email"), text("home")) {
        (Some(id), Some(email), Some(home)) => Ok(Some(AgyTarget {
            id,
            email,
            home: PathBuf::from(home),
        })),
        _ => Err(Failure::failed("The daemon named no Antigravity account.")),
    }
}

pub(crate) fn choose(
    socket: &Path,
    account: &str,
    model: Option<&str>,
) -> Result<Option<AgyTarget>, Failure> {
    let mut client =
        Client::connect_with_timeout(socket, ClientKind::Cli, env!("CARGO_PKG_VERSION"), CALL)
            .map_err(|e| Failure::from_client(Some(DELEGATE_AGY_ACCOUNT), e))?;
    let mut args = json!({"account": account});
    if let Some(model) = model {
        args["model"] = json!(model);
    }
    let reply = client
        .call(DELEGATE_AGY_ACCOUNT, args)
        .map_err(|e| Failure::from_client(Some(DELEGATE_AGY_ACCOUNT), e))?;
    target_of(&reply)
}

pub(crate) fn release(socket: &Path, target: &AgyTarget) {
    let Ok(mut client) = Client::connect_with_timeout(
        socket,
        ClientKind::Cli,
        env!("CARGO_PKG_VERSION"),
        DONE_CALL,
    ) else {
        return;
    };
    let _ = client.call(DELEGATE_AGY_DONE, json!({"id": target.id}));
}

fn moved(path: &Path, real_home: &Path, scoped_home: &Path) -> PathBuf {
    match path.strip_prefix(real_home) {
        Ok(rest) => scoped_home.join(rest),
        Err(_) => scoped_home.join(".gemini").join("antigravity-cli"),
    }
}

pub(crate) fn point_at(deps: &mut Deps, target: &AgyTarget, real_home: &Path, agy_dir: &Path) {
    let scoped_agy = moved(agy_dir, real_home, &target.home);
    deps.agy_home = Some(target.home.clone());
    deps.agy_media_root = scoped_agy.join("brain");
    deps.agy_trust = deps.agy_trust.take().map(|files| Files {
        claude_json: files.claude_json,
        settings: scoped_agy.join("settings.json"),
    });
}

#[cfg(test)]
#[path = "delegate_agy_cli_tests.rs"]
mod tests;
