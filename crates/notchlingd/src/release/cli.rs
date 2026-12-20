use crate::contract::{self, Failure};
use crate::jobs_cli::scan;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: notchling release smoke record --version <X.Y.Z> --result <pass|fail> --machine <name> [--build <beta|main>] [--project <owner/repo>] [--json] [--socket <path>]\n       notchling release smoke status [--version <X.Y.Z>] [--json] [--socket <path>]\n       notchling release smoke run --version <X.Y.Z> [--machine <name>] [--no-wait] [--timeout <seconds>] [--json]\n       notchling release cut --version <X.Y.Z> --project <owner/repo> [--json] [--socket <path>]\n       notchling release promote --version <X.Y.Z> [--json] [--socket <path>]\n       notchling release switch on|off [--json] [--socket <path>]\n       smoke record keeps what a smoke run found; smoke status lists the records and says whether a version may be promoted; smoke run starts tools/release/smoke.sh on a machine (m1 by default) with notchling dispatch, and the user says yes on its card; cut puts a card in front of the user to cut a Beta, and needs the release switch; promote moves a Beta to Stable and is refused without a passing smoke record for that version on the Beta build; switch off turns the release switch off, which any agent may do; only the user turns it on";
pub const OWN: [&str; 6] = [
    "--version",
    "--result",
    "--machine",
    "--build",
    "--project",
    "--timeout",
];
pub const SMOKE_MACHINE: &str = "m1";
pub const SMOKE_SCRIPT: &str = "tools/release/smoke.sh";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SmokeRecord {
        version: String,
        result: String,
        machine: String,
        build: Option<String>,
    },
    SmokeStatus {
        version: Option<String>,
    },
    SmokeRun {
        version: String,
        machine: String,
    },
    Cut {
        version: String,
    },
    Promote {
        version: String,
    },
    SwitchOn,
    SwitchOff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub action: Action,
    pub project: Option<String>,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let scanned = scan(args, USAGE, &OWN)?;
    let one = |name: &str| scanned.one(name).map(str::to_string);
    let need = |name: &str| one(name).ok_or_else(|| format!("--{name} is needed.\n{USAGE}"));
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let action = match words.as_slice() {
        ["smoke", "record"] => Action::SmokeRecord {
            version: need("version")?,
            result: need("result")?,
            machine: need("machine")?,
            build: one("build"),
        },
        ["smoke", "status"] => Action::SmokeStatus {
            version: one("version"),
        },
        ["smoke", "run"] => Action::SmokeRun {
            version: need("version")?,
            machine: one("machine").unwrap_or_else(|| SMOKE_MACHINE.to_string()),
        },
        ["cut"] => Action::Cut {
            version: need("version")?,
        },
        ["promote"] => Action::Promote {
            version: need("version")?,
        },
        ["switch", "on"] => Action::SwitchOn,
        ["switch", "off"] => Action::SwitchOff,
        _ => return Err(USAGE.to_string()),
    };
    let project = one("project");
    if matches!(action, Action::Cut { .. }) && project.is_none() {
        return Err(format!("--project is needed.\n{USAGE}"));
    }
    Ok(Args {
        action,
        project,
        json: scanned.json,
        socket: scanned.socket,
    })
}

pub fn request(args: &Args) -> Option<(&'static str, Value)> {
    let mut body = json!({});
    if let Some(project) = &args.project {
        body["project"] = json!(project);
    }
    Some(match &args.action {
        Action::SmokeRecord {
            version,
            result,
            machine,
            build,
        } => {
            body["version"] = json!(version);
            body["result"] = json!(result);
            body["machine"] = json!(machine);
            if let Some(build) = build {
                body["build"] = json!(build);
            }
            (ops::RELEASE_SMOKE_RECORD, body)
        }
        Action::SmokeStatus { version } => {
            if let Some(version) = version {
                body["version"] = json!(version);
            }
            (ops::RELEASE_SMOKE_STATUS, body)
        }
        Action::SmokeRun { .. } => return None,
        Action::Cut { version } => {
            body["version"] = json!(version);
            (ops::RELEASE_CUT, body)
        }
        Action::Promote { version } => {
            body["version"] = json!(version);
            (ops::RELEASE_PROMOTE, body)
        }
        Action::SwitchOn => (ops::RELEASE_SWITCH_ON, body),
        Action::SwitchOff => (ops::RELEASE_SWITCH_OFF, body),
    })
}

pub fn smoke_dispatch_args(machine: &str, version: &str, passed: &[String]) -> Vec<String> {
    let mut args = vec![
        machine.to_string(),
        "--tool".to_string(),
        "shell".to_string(),
        "--command".to_string(),
        format!("sh {SMOKE_SCRIPT} {version}"),
        "--reason".to_string(),
        format!("Smoke run for Notchling {version}"),
    ];
    args.extend(passed.iter().cloned());
    args
}

pub fn passed_on(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "smoke" | "run" => {}
            "--version" | "--machine" | "--build" | "--project" | "--result" => {
                rest.next();
            }
            _ => out.push(arg.clone()),
        }
    }
    out
}

pub fn shown(args: &Args, reply: &Value) -> String {
    if args.json {
        return contract::pretty(reply);
    }
    match &args.action {
        Action::SmokeRecord {
            version,
            result,
            machine,
            ..
        } => {
            let offered = reply["offered"].as_bool() == Some(true);
            let tail = if offered {
                " A card offers to cut the Beta."
            } else {
                ""
            };
            format!("Kept: smoke run {result} for {version} on {machine}.{tail}")
        }
        Action::SmokeStatus { .. } => {
            let records = reply["records"].as_array().cloned().unwrap_or_default();
            let mut lines = vec![format!(
                "Release switch: {}",
                if reply["switchOn"].as_bool() == Some(true) {
                    "on"
                } else {
                    "off"
                }
            )];
            for r in &records {
                lines.push(format!(
                    "{} {} on {} ({} build)",
                    r["version"].as_str().unwrap_or_default(),
                    r["result"].as_str().unwrap_or_default(),
                    r["machine"].as_str().unwrap_or_default(),
                    r["build"].as_str().unwrap_or_default()
                ));
            }
            if records.is_empty() {
                lines.push("No smoke records.".to_string());
            }
            match reply["canPromote"].as_bool() {
                Some(true) => lines.push("It may be promoted to Stable.".to_string()),
                Some(false) => lines.push(format!(
                    "It may not be promoted: {}.",
                    reply["why"].as_str().unwrap_or_default().replace('_', " ")
                )),
                None => {}
            }
            lines.join("\n")
        }
        Action::SmokeRun { .. } => String::new(),
        Action::Cut { version } => format!("Asked the user to cut Beta {version}."),
        Action::Promote { version } => format!("Promoted {version} to Stable."),
        Action::SwitchOn => "The release switch is on.".to_string(),
        Action::SwitchOff => "The release switch is off.".to_string(),
    }
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(message) => return Failure::usage(message).report(json),
    };
    let Some((op, body)) = request(&parsed) else {
        if let Action::SmokeRun { version, machine } = &parsed.action {
            return crate::jobs_cli::dispatch(&smoke_dispatch_args(
                machine,
                version,
                &passed_on(args),
            ));
        }
        return Failure::usage(USAGE.to_string()).report(json);
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    match contract::call(&mut client, op, body) {
        Ok(reply) => {
            let _ = writeln!(std::io::stdout(), "{}", shown(&parsed, &reply));
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

#[path = "../commands/release.rs"]
pub mod commands;

#[cfg(test)]
#[path = "cli_tests.rs"]
mod release_cli_tests;
