use crate::contract::{self, Failure};
use crate::delivery_ops::MAX_DAYS;
use crate::delivery_text;
use crate::jobs_cli::scan;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const USAGE: &str = "Usage: notchling delivery metrics [--project <owner/repo>] [--days <n>] [--json] [--socket <path>]\n       notchling delivery status [--project <owner/repo>] [--json] [--socket <path>]\n       notchling delivery config get [<key>] --project <owner/repo> [--json] [--socket <path>]\n       notchling delivery config set <key> <value> --project <owner/repo> [--json] [--socket <path>]\n       config set writes nothing: it prints the new file and what changed; put it on a branch and open a pull request";

pub const WAIT: Duration = Duration::from_secs(150);

pub const OWN: [&str; 2] = ["--project", "--days"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Metrics { days: Option<u32> },
    Status,
    ConfigGet { key: Option<String> },
    ConfigSet { key: String, value: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub action: Action,
    pub project: Option<String>,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

fn days_of(text: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(n) if (1..=MAX_DAYS).contains(&n) => Ok(n),
        _ => Err(format!(
            "--days needs a number from 1 to {MAX_DAYS}.\n{USAGE}"
        )),
    }
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let scanned = scan(args, USAGE, &OWN)?;
    let project = scanned.one("project").map(str::to_string);
    let days = scanned.one("days").map(days_of).transpose()?;
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let action = match words.as_slice() {
        ["metrics"] => Action::Metrics { days },
        ["status"] => Action::Status,
        ["config", "get"] => Action::ConfigGet { key: None },
        ["config", "get", key] => Action::ConfigGet {
            key: Some((*key).to_string()),
        },
        ["config", "set", key, value] => Action::ConfigSet {
            key: (*key).to_string(),
            value: (*value).to_string(),
        },
        _ => return Err(USAGE.to_string()),
    };
    if days.is_some() && !matches!(action, Action::Metrics { .. }) {
        return Err(format!("--days goes only with metrics.\n{USAGE}"));
    }
    let needs_project = matches!(action, Action::ConfigGet { .. } | Action::ConfigSet { .. });
    if needs_project && project.is_none() {
        return Err(format!("--project is needed.\n{USAGE}"));
    }
    Ok(Args {
        action,
        project,
        json: scanned.json,
        socket: scanned.socket,
    })
}

pub fn request(args: &Args) -> (&'static str, Value) {
    let mut body = json!({});
    if let Some(project) = &args.project {
        body["project"] = json!(project);
    }
    match &args.action {
        Action::Metrics { days } => {
            if let Some(days) = days {
                body["days"] = json!(days);
            }
            (ops::DELIVERY_METRICS, body)
        }
        Action::Status => (ops::DELIVERY_STATUS, body),
        Action::ConfigGet { key } => {
            if let Some(key) = key {
                body["key"] = json!(key);
            }
            (ops::DELIVERY_CONFIG_GET, body)
        }
        Action::ConfigSet { key, value } => {
            body["set"] = json!([{"key": key, "value": value}]);
            (ops::DELIVERY_CONFIG_GET, body)
        }
    }
}

pub fn shown(args: &Args, reply: &Value, now: u64) -> String {
    if args.json {
        return contract::pretty(reply);
    }
    match &args.action {
        Action::Metrics { .. } => delivery_text::metrics(reply),
        Action::Status => delivery_text::status(reply, now),
        Action::ConfigGet { key } => delivery_text::config_get(reply, key.as_deref()),
        Action::ConfigSet { .. } => delivery_text::config_set(reply),
    }
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(message) => return Failure::usage(message).report(json),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(WAIT);
    let (op, body) = request(&parsed);
    match contract::call(&mut client, op, body) {
        Ok(reply) => {
            let _ = writeln!(std::io::stdout(), "{}", shown(&parsed, &reply, clock()));
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}
