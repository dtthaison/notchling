use crate::contract::{self, Failure};
use crate::jobs_cli::scan;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: notchling release smoke record --version <X.Y.Z> --result <pass|fail> --machine <name> [--build <beta|main>] [--beta <N>] [--job <id>] [--project <owner/repo>] [--json] [--socket <path>]\n       notchling release smoke status [--version <X.Y.Z>] [--beta <N>] [--json] [--socket <path>]\n       notchling release smoke run --version <X.Y.Z> --project <owner/repo> [--beta <N>] [--machine <name>] [--json] [--socket <path>]\n       notchling release cut --version <X.Y.Z> --project <owner/repo> [--json] [--socket <path>]\n       notchling release promote --version <X.Y.Z> --beta <N> --project <owner/repo> [--json] [--socket <path>]\n       notchling release switch on|off [--json] [--socket <path>]\n       smoke record keeps what a smoke run found; smoke status lists the records and says whether a version may be promoted; smoke run starts tools/release/smoke.sh on a machine (release.smokeMachine by default) on the bundle path release.bundles names for it, as a job the user says yes to on its card, and an agent records its pass with --job; cut puts a card in front of the user to cut a Beta, and needs the release switch; promote asks the user on a card to move that exact Beta to Stable, and is refused without a passing smoke record for that Beta; switch off turns the release switch off, which any agent may do; only the user turns it on";
pub const OWN: [&str; 7] = [
    "--version",
    "--result",
    "--machine",
    "--build",
    "--project",
    "--beta",
    "--job",
];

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
        machine: Option<String>,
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
    pub beta: Option<u32>,
    pub job: Option<String>,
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
            machine: one("machine"),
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
    let needs_project = matches!(
        action,
        Action::Cut { .. } | Action::SmokeRun { .. } | Action::Promote { .. }
    );
    if needs_project && project.is_none() {
        return Err(format!("--project is needed.\n{USAGE}"));
    }
    let beta = match one("beta") {
        Some(word) => Some(
            word.parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("--beta is a number like 2.\n{USAGE}"))?,
        ),
        None => None,
    };
    if matches!(action, Action::Promote { .. }) && beta.is_none() {
        return Err(format!("--beta is needed.\n{USAGE}"));
    }
    let job = one("job");
    Ok(Args {
        action,
        project,
        beta,
        job,
        json: scanned.json,
        socket: scanned.socket,
    })
}

pub fn request(args: &Args) -> (&'static str, Value) {
    let mut body = json!({});
    if let Some(project) = &args.project {
        body["project"] = json!(project);
    }
    if let Some(beta) = args.beta {
        body["beta"] = json!(beta);
    }
    if let Some(job) = &args.job {
        body["job"] = json!(job);
    }
    match &args.action {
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
        Action::SmokeRun { version, machine } => {
            body["version"] = json!(version);
            if let Some(machine) = machine {
                body["machine"] = json!(machine);
            }
            (ops::RELEASE_SMOKE_RUN, body)
        }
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
    }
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
        Action::SmokeRun { version, .. } => {
            format!(
                "Asked the user to run the smoke script for {version}; the job is {}.",
                reply["job"].as_str().unwrap_or("not started")
            )
        }
        Action::Cut { version } => format!("Asked the user to cut Beta {version}."),
        Action::Promote { version } => {
            if reply["asked"].as_bool() == Some(true) {
                format!("Asked the user on a card to promote {version} to Stable.")
            } else {
                format!("Promoted {version} to Stable.")
            }
        }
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
    let (op, body) = request(&parsed);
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
