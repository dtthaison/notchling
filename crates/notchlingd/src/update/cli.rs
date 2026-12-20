use crate::contract::{self, Failure, OK};
use crate::jobs_cli::{consent_of, scan, through_card};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: notchling update status|check|download|install [--wait] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]";

fn show(json: bool, value: &Value) -> i32 {
    let text = match json {
        true => value.to_string(),
        false => contract::pretty(value),
    };
    match writeln!(std::io::stdout(), "{text}") {
        Ok(()) => OK,
        Err(_) => 1,
    }
}

fn plain(args: &[String], op: &str, body: Value) -> i32 {
    let json = contract::wants_json(args);
    let mut client = match contract::connect(None) {
        Ok(client) => client,
        Err(failure) => return failure.report(json),
    };
    match contract::call(&mut client, op, body) {
        Ok(reply) => show(json, &reply),
        Err(failure) => failure.report(json),
    }
}

fn apply(args: &[String]) -> i32 {
    let mut plan: Option<PathBuf> = None;
    let mut socket: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--plan" => plan = rest.next().map(PathBuf::from),
            "--socket" => socket = rest.next().map(PathBuf::from),
            _ => {}
        }
    }
    let Some(plan) = plan.filter(|p| p.is_absolute()) else {
        return Failure::usage(USAGE.to_string()).report(false);
    };
    match crate::update_helper::apply(&plan, socket) {
        Ok(_) => OK,
        Err(_) => 1,
    }
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let Some(word) = args.first() else {
        return Failure::usage(USAGE.to_string()).report(json);
    };
    let rest = &args[1..];
    match word.as_str() {
        "status" => plain(rest, ops::UPDATE_STATUS, json!({})),
        "check" => plain(rest, ops::UPDATE_CHECK, json!({})),
        "download" => {
            let wait = rest.iter().any(|a| a == "--wait");
            plain(rest, ops::UPDATE_DOWNLOAD, json!({"wait": wait}))
        }
        "install" => install(rest),
        "apply" => apply(rest),
        _ => Failure::usage(USAGE.to_string()).report(json),
    }
}

fn install(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, USAGE, &[]) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut body = json!({"consent": consent_of(&scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    through_card(ops::UPDATE_INSTALL, body, &scanned, USAGE, |reply, _| {
        let to = reply
            .pointer("/request/change/to")
            .and_then(Value::as_str)
            .unwrap_or("the new version");
        format!("Done: Notchling updates to {to} (the user said yes). It restarts on its own.")
    })
}
