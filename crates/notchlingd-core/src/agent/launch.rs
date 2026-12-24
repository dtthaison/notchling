use crate::acting_ops::{bad, ActingOps};
use notchling_agent::defaults::{self, Defaults};
use notchling_agent::endpoints::{names_a_model, Registry, Saved, FILE};
use notchling_agent::permission::Mode;
use notchling_engine::control::plan::Command;
use notchling_engine::tools::notchling_agent::list::ROW_PREFIX;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const AGENT_MODES: [&str; 3] = ["plan", "ask", "edits"];
pub const DEFAULT_MODE: &str = "ask";
const OPEN: &str = "/usr/bin/open";
const OPEN_WAIT: Duration = Duration::from_secs(15);
const DIR: &str = "agent-launch";
const NAMED: usize = 20;
static LAUNCHES: AtomicU64 = AtomicU64::new(0);

pub const USAGE: &str = "A Notchling Agent session takes {\"tool\": \"agent\", \"folder\": \"/absolute/path\", \"endpoint\": a saved endpoint's name, \"model\": text, \"mode\": \"plan\"|\"ask\"|\"edits\"}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub host: String,
    pub models: Vec<String>,
}

impl Listed {
    pub fn of(row: &Saved) -> Listed {
        Listed {
            name: row.name.clone(),
            host: row.host(),
            models: row.offered(),
        }
    }
}

pub fn listed(file: &Path, name: &str) -> Option<Listed> {
    Registry::load(file).ok()?.get(name).map(Listed::of)
}

pub(crate) fn unlisted(row: &Listed, model: &str) -> ApiError {
    let named = row.models[..row.models.len().min(NAMED)].join(", ");
    let more = match row.models.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let name = &row.name;
    bad(format!(
        "{name} doesn't list the model {model}: {named}{more}. If it serves that model anyway, test the model first: notchling agent endpoint test {name} --model {model}"
    ))
    .with_reason("bad_value")
    .with_field("field", json!("model"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub endpoint: String,
    pub model: String,
    pub mode: String,
    pub network: Option<bool>,
}

impl Pick {
    pub fn change(&self) -> Value {
        let mut change = json!({"endpoint": self.endpoint, "model": self.model, "mode": self.mode});
        if let Some(network) = self.network {
            change["network"] = json!(network);
        }
        change
    }
}

fn word(args: &Value, key: &str) -> Result<Option<String>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if names_a_model(s) => Ok(Some(s.clone())),
        _ => Err(bad(USAGE)),
    }
}

pub fn check_pick(
    args: &Value,
    allow_full: bool,
    defaults: &Defaults,
    lookup: impl Fn(&str) -> Option<Listed>,
) -> Result<Pick, ApiError> {
    let named = word(args, "endpoint")?.map(|n| n.to_lowercase());
    let from_default = named.is_none();
    let name = named
        .or_else(|| defaults.endpoint.clone())
        .ok_or_else(|| bad(USAGE))?;
    let model = word(args, "model")?.ok_or_else(|| bad(USAGE))?;
    let named_mode = word(args, "mode")?.map(|m| m.to_lowercase());
    let mode_from_default = named_mode.is_none();
    let mode = named_mode
        .or_else(|| defaults.mode.clone())
        .unwrap_or_else(|| DEFAULT_MODE.to_string());
    if mode == "full" {
        if !allow_full {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "Only you can start a session in Full mode, in Notchling.",
            )
            .with_reason("never"));
        }
    } else if mode == "auto" {
        if !allow_full && !mode_from_default {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "Only you can start a session in Auto mode, in Notchling, or make Auto the Default Mode.",
            )
            .with_reason("never"));
        }
    } else if !AGENT_MODES.contains(&mode.as_str()) {
        return Err(bad(USAGE).with_reason("bad_value"));
    }
    Mode::parse(&mode).map_err(bad)?;
    let Some(endpoint) = lookup(&name) else {
        let message = if from_default {
            defaults::stale(&name)
        } else {
            format!("There is no endpoint named {name}.")
        };
        return Err(bad(message)
            .with_reason("bad_value")
            .with_field("field", json!("endpoint")));
    };
    if !endpoint.models.is_empty() && !endpoint.models.contains(&model) {
        return Err(unlisted(&endpoint, &model));
    }
    let network = match args.get("network") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(on)) => Some(*on),
        _ => return Err(bad(USAGE).with_reason("bad_value")),
    };
    Ok(Pick {
        endpoint: endpoint.name,
        model,
        mode,
        network,
    })
}

pub fn argv(exe: &str, folder: &str, pick: &Pick) -> Vec<String> {
    [
        exe,
        "agent",
        folder,
        "--endpoint",
        &pick.endpoint,
        "--model",
        &pick.model,
        "--mode",
        &pick.mode,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub fn script(argv: &[String], folder: &str) -> String {
    let line: Vec<String> = argv.iter().map(|a| shell_quote(a)).collect();
    format!(
        "#!/bin/zsh\nrm -f -- \"$0\"\ncd {} || exit 1\nexec {}\n",
        shell_quote(folder),
        line.join(" ")
    )
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let path = dir.join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(path)
}

#[cfg(not(unix))]
fn write_script(_: &Path, _: &str, _: &str) -> std::io::Result<PathBuf> {
    Err(std::io::Error::other("not supported here"))
}

impl ActingOps {
    pub(crate) fn new_agent_session(&self, args: &Value) -> Result<Value, ApiError> {
        let folder = args
            .get("folder")
            .and_then(Value::as_str)
            .filter(|f| f.starts_with('/') && !f.contains('\0'))
            .ok_or_else(|| bad(USAGE))?;
        if !Path::new(folder).is_dir() {
            return Err(bad("That folder doesn't exist.").with_reason("bad_value"));
        }
        let data = self
            .agent_data
            .as_ref()
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, "Notchling Agent can't start here."))?;
        let pick = check_pick(args, true, &Defaults::read(data), |name| {
            listed(&data.join(FILE), name)
        })?;
        if args.get("terminal").and_then(Value::as_bool) != Some(true) {
            let id = self.hosts()?.start(folder, &pick)?;
            return Ok(json!({
                "started": true, "tool": "notchling", "folder": folder,
                "session": format!("{}{id}", ROW_PREFIX),
                "endpoint": pick.endpoint, "model": pick.model, "mode": pick.mode,
            }));
        }
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "notchling".to_string());
        let text = script(&argv(&exe, folder, &pick), folder);
        let name = format!(
            "agent-{}-{}-{}.command",
            std::process::id(),
            crate::acting_ops::now_ms(),
            LAUNCHES.fetch_add(1, Ordering::Relaxed)
        );
        let dir = data.join(DIR);
        let path = write_script(&dir, &name, &text)
            .map_err(|e| ApiError::new(ErrorCode::Failed, format!("couldn't start it: {e}")))?;
        let command = Command::new(&[OPEN, &path.to_string_lossy()]);
        match self.launcher.run(&command, OPEN_WAIT) {
            Ok(out) if out.code == 0 => Ok(json!({
                "started": true, "tool": "notchling", "folder": folder,
                "endpoint": pick.endpoint, "model": pick.model, "mode": pick.mode,
            })),
            Ok(out) => {
                let _ = std::fs::remove_file(&path);
                Err(ApiError::new(
                    ErrorCode::Failed,
                    out.combined().trim().to_string(),
                ))
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(ApiError::new(ErrorCode::Failed, e.to_string()))
            }
        }
    }
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
