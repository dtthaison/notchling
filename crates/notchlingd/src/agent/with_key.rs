use crate::agent_vault::KEYS_VAR;
use crate::contract::{self, Failure};
use crate::vault_cli::{shown, write_ran};
use crate::vault_ops::vault_exec::MAX_ARGV;
use notchling_agent::cli::{Deps, BAD_REQUEST, FAILED, OK};
use notchling_agent::endpoint_keys::{needs, Needs};
use notchling_agent::mcp::vault::wait_cancellable;
use notchling_engine::vault::{exec, USE_TIMEOUT};
use notchling_local_api::{ops, ClientError, ErrorCode};
use notchling_locale::delegate as words;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

const TIDY_END: Duration = Duration::from_secs(60);

pub fn run(
    args: &[String],
    deps: &Deps,
    location: Option<(&Path, &Path)>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Option<i32> {
    if !cfg!(unix) {
        return None;
    }
    let (_, socket) = location?;
    let needs = needs(args, deps, location)?;
    if needs.terminal {
        let _ = writeln!(err, "{}", words::agent_key_terminal(&needs.endpoint, "-p"));
        return Some(BAD_REQUEST);
    }
    let mut say = |line: &str, code: i32| {
        let _ = writeln!(err, "{line}");
        Some(code)
    };
    let argv = match argv(args, &needs) {
        _ if needs.unsandboxed => Err(words::agent_key_unsandboxed("--no-sandbox")),
        argv => argv,
    };
    let argv = match argv {
        Ok(argv) => argv,
        Err(_) if needs.only_spare() => return None,
        Err(line) => return say(&line, BAD_REQUEST),
    };
    let (needs, answer) = with_fallback(needs, |needs| ask(&argv, needs, socket, deps))?;
    let ran = match answer {
        Ok(ran) => ran,
        Err(Stop::NotRun(failure) | Stop::Lost(failure)) => {
            let line = words::agent_key_refused(&needs.endpoint, &failure.line());
            return say(&line, failure.exit);
        }
        Err(Stop::Ended(line)) => return say(&line, FAILED),
    };
    let code = write_ran(&ran, out, err);
    if code == exec::STOPPED_RUN {
        let _ = writeln!(err, "{}", words::agent_key_stopped());
    }
    Some(if ran.cut && code == OK { FAILED } else { code })
}

#[derive(Debug)]
enum Stop {
    NotRun(Failure),
    Lost(Failure),
    Ended(String),
}

fn answered(failure: &Failure) -> bool {
    matches!(failure.exit, contract::DENIED | contract::EXPIRED)
}

fn with_fallback(
    needs: Needs,
    mut ask: impl FnMut(&Needs) -> Result<exec::Ran, Stop>,
) -> Option<(Needs, Result<exec::Ran, Stop>)> {
    let first = ask(&needs);
    let again = matches!(&first, Err(Stop::NotRun(failure)) if !answered(failure));
    if !again || needs.spare.is_none() {
        return Some((needs, first));
    }
    let needs = needs.without_spare();
    if needs.keys.is_empty() {
        return None;
    }
    let answer = ask(&needs);
    Some((needs, answer))
}

fn stop_of(e: ClientError) -> Stop {
    let not_run = matches!(&e, ClientError::Api(e) if e.code != ErrorCode::Internal);
    let failure = Failure::from_client(Some(ops::VAULT_USE), e);
    if not_run {
        Stop::NotRun(failure)
    } else {
        Stop::Lost(failure)
    }
}

fn ask(argv: &[String], needs: &Needs, socket: &Path, deps: &Deps) -> Result<exec::Ran, Stop> {
    let request = request(argv, needs);
    let limit = USE_TIMEOUT + exec::RUN_LIMIT;
    let path = socket.to_path_buf();
    let asked = wait_cancellable(&deps.cancel, limit, move || -> Result<Value, Stop> {
        let mut client = contract::connect(Some(&path)).map_err(Stop::NotRun)?;
        client.set_timeout(limit);
        client.call(ops::VAULT_USE, request).map_err(stop_of)
    });
    let reply = asked.map_err(Stop::Ended)??;
    exec::Ran::from_json(&reply).ok_or_else(|| Stop::Ended(words::agent_key_stopped().to_string()))
}

fn argv(args: &[String], needs: &Needs) -> Result<Vec<String>, String> {
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| words::agent_key_refused(&needs.endpoint, &e.to_string()))?;
    let mut argv = vec![program.to_string_lossy().into_owned(), "agent".to_string()];
    argv.extend(args.iter().cloned());
    let most = (exec::RUN_LIMIT - TIDY_END).as_secs();
    if needs.timeout.is_some_and(|seconds| seconds > most) {
        argv.extend(["--timeout".to_string(), most.to_string()]);
    }
    if argv.iter().map(String::len).sum::<usize>() > MAX_ARGV {
        return Err(words::agent_key_long(&(MAX_ARGV / 1024).to_string()));
    }
    Ok(argv)
}

fn request(argv: &[String], needs: &Needs) -> Value {
    let mut env: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    env.insert(KEYS_VAR.to_string(), json!(needs.keys).to_string());
    let folder = std::env::current_dir()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    let names: Vec<&str> = needs.keys.iter().map(|key| key.entry.as_str()).collect();
    json!({"names": names, "command": shown(argv), "argv": argv, "folder": folder, "env": env})
}

#[cfg(test)]
#[path = "with_key_tests.rs"]
mod tests;
