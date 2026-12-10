use crate::contract::{self, Failure};
use notchling_engine::delegate::agy_trust::Files;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const CALL: Duration = Duration::from_secs(30);
const EMPTY_SETTINGS: &str = "{}\n";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgyTarget {
    pub id: String,
    pub email: String,
    pub home: PathBuf,
    pub claim: String,
}

pub(crate) type Call<'a> = dyn FnMut(&str, Value) -> Result<Value, Failure> + 'a;

pub(crate) struct Places<'a> {
    pub real_home: &'a Path,
    pub agy_dir: &'a Path,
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
    match (text("id"), text("email"), text("home"), text("claim")) {
        (Some(id), Some(email), Some(home), Some(claim)) => Ok(Some(AgyTarget {
            id,
            email,
            home: PathBuf::from(home),
            claim,
        })),
        _ => Err(Failure::failed("The daemon named no Antigravity account.")),
    }
}

pub(crate) fn socket_call(
    socket: &Path,
    timeout: Duration,
) -> impl FnMut(&str, Value) -> Result<Value, Failure> + '_ {
    move |op, args| {
        let mut client = Client::connect_with_timeout(
            socket,
            ClientKind::Cli,
            env!("CARGO_PKG_VERSION"),
            timeout,
        )
        .map_err(|e| Failure::from_client(Some(op), e))?;
        client
            .call(op, args)
            .map_err(|e| Failure::from_client(Some(op), e))
    }
}

pub(crate) fn choose(
    call: &mut Call<'_>,
    account: &str,
    model: Option<&str>,
) -> Result<Option<AgyTarget>, Failure> {
    let mut args = json!({"account": account});
    if let Some(model) = model {
        args["model"] = json!(model);
    }
    target_of(&call(DELEGATE_AGY_ACCOUNT, args)?)
}

pub(crate) fn release(call: &mut Call<'_>, target: &AgyTarget) {
    let _ = call(
        DELEGATE_AGY_DONE,
        json!({"id": target.id, "claim": target.claim}),
    );
}

pub(crate) fn prepare(
    call: &mut Call<'_>,
    deps: &mut Deps,
    (account, model): (&str, Option<&str>),
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    let Some(target) = choose(call, account, model)? else {
        return Ok(None);
    };
    if let Err(failure) = point_at(deps, &target, places) {
        release(call, &target);
        return Err(failure);
    }
    Ok(Some(target))
}

pub(crate) fn begin(
    call: &mut Call<'_>,
    deps: &mut Deps,
    (args, cwd): (&[String], &Path),
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    if !wants_agy(args) {
        return Ok(None);
    }
    let Ok(parsed) = notchling_engine::delegate::options::parse(args, cwd, Some(places.real_home))
    else {
        return Ok(None);
    };
    let Some(account) = parsed.account.as_deref() else {
        return Ok(None);
    };
    prepare(
        call,
        deps,
        (account, parsed.options.model.as_deref()),
        places,
    )
}

fn moved(path: &Path, real_home: &Path, scoped_home: &Path) -> PathBuf {
    match path.strip_prefix(real_home) {
        Ok(rest) => scoped_home.join(rest),
        Err(_) => scoped_home.join(".gemini").join("antigravity-cli"),
    }
}

fn seed_settings(real: &Path, scoped: &Path) -> std::io::Result<()> {
    if scoped.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(real).unwrap_or_else(|_| EMPTY_SETTINGS.to_string());
    if let Some(dir) = scoped.parent() {
        std::fs::create_dir_all(dir)?;
    }
    notchling_platform::files::write_private(scoped, text.as_bytes())
        .map_err(|e| std::io::Error::other(e.to_string()))
}

pub(crate) fn point_at(
    deps: &mut Deps,
    target: &AgyTarget,
    places: &Places<'_>,
) -> Result<(), Failure> {
    let scoped_agy = moved(places.agy_dir, places.real_home, &target.home);
    let settings = scoped_agy.join("settings.json");
    seed_settings(&places.agy_dir.join("settings.json"), &settings)
        .map_err(|_| Failure::failed(notchling_locale::delegate::agy_not_prepared()))?;
    deps.agy_home = Some(target.home.clone());
    deps.agy_media_root = scoped_agy.join("brain");
    deps.agy_trust = deps.agy_trust.take().map(|files| Files {
        claude_json: files.claude_json,
        settings,
    });
    Ok(())
}

#[cfg(test)]
#[path = "delegate_agy_cli_tests.rs"]
mod tests;
