use notchling_engine::vault::exec::Run;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const MAX_ARGV: usize = 64 * 1024;
pub const MAX_ENV: usize = 256 * 1024;
pub const VALUES_RETIRED: &str = "values_retired";

pub fn retired() -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "The Vault no longer gives secret values to callers; the daemon runs the command itself. Update Notchling, then run notchling secret <name> -- <command> again.",
    )
    .with_reason(VALUES_RETIRED)
}

fn bad() -> ApiError {
    ApiError::bad_request(
        "vault.use takes {names: [name, …], argv: [program, args…], folder: absolute path, env?: {NAME: text}}",
    )
}

pub fn run_of(args: &Value) -> Result<Run, ApiError> {
    let Some(list) = args.get("argv") else {
        return Err(retired());
    };
    let argv: Vec<String> = list
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|a| a.as_str().map(str::to_string).ok_or_else(bad))
        .collect::<Result<_, _>>()?;
    if argv.is_empty() || argv.iter().map(String::len).sum::<usize>() > MAX_ARGV {
        return Err(bad());
    }
    let folder = args.get("folder").and_then(Value::as_str).ok_or_else(bad)?;
    let cwd = PathBuf::from(folder);
    if !cwd.is_absolute() {
        return Err(ApiError::bad_request(
            "The folder to run in must be an absolute path.",
        ));
    }
    let mut env = BTreeMap::new();
    let mut size = 0usize;
    if let Some(given) = args.get("env").filter(|v| !v.is_null()) {
        for (name, value) in given.as_object().ok_or_else(bad)? {
            let value = value.as_str().ok_or_else(bad)?;
            size += name.len() + value.len();
            if size > MAX_ENV || name.is_empty() || name.contains('=') || name.contains('\0') {
                return Err(bad());
            }
            env.insert(name.clone(), value.to_string());
        }
    }
    Ok(Run {
        argv,
        cwd: Some(cwd),
        env,
    })
}

pub fn folder_of(run: &Run) -> String {
    run.cwd
        .as_ref()
        .map(|c| c.display().to_string())
        .unwrap_or_default()
}
