use crate::bots_cli::Plan;
use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling outputs [--project <project>] [--bot <bot>] [--kind <kind>[,<kind>]] [--pinned true|false] [--limit <n>] [--before <id>]\n       notchling output <id> [--save <absolute path>] [--max-bytes <n>]\n       notchling output pin <id>\n       notchling output remove <id> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run]\n       ids look like o-12; remove asks the user on a card; every command takes [--json]";

pub const WORK_USAGE: &str = "Usage: notchling work outputs <item> [--kind <kind>[,<kind>]] [--run <run>] [--limit <n>] [--before <id>]\n       notchling work output add <item> <path> --kind <kind>\n       every command takes [--json]";

pub const OWN: [&str; 9] = [
    "--project",
    "--bot",
    "--kind",
    "--pinned",
    "--limit",
    "--before",
    "--save",
    "--max-bytes",
    "--run",
];

fn number(scanned: &Scanned, name: &str, usage: &str) -> Result<Option<u64>, String> {
    match scanned.one(name) {
        Some(text) => text
            .parse::<u64>()
            .map(Some)
            .map_err(|_| format!("--{name} takes a number.\n{usage}")),
        None => Ok(None),
    }
}

fn filters(mut args: Value, scanned: &Scanned, usage: &str) -> Result<Value, String> {
    for name in ["project", "bot", "run", "before"] {
        if let Some(v) = scanned.one(name) {
            args[name] = json!(v);
        }
    }
    if let Some(kinds) = scanned.one("kind") {
        let list: Vec<&str> = kinds
            .split(',')
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .collect();
        args["kinds"] = json!(list);
    }
    if let Some(limit) = number(scanned, "limit", usage)? {
        args["limit"] = json!(limit);
    }
    if let Some(v) = scanned.one("pinned") {
        args["pinned"] = json!(match v {
            "true" => true,
            "false" => false,
            _ => return Err(format!("--pinned takes true or false.\n{usage}")),
        });
    }
    Ok(args)
}

fn absolute(path: &str) -> Result<String, String> {
    let given = std::path::Path::new(path);
    if given.is_absolute() {
        return Ok(path.to_string());
    }
    let here = std::env::current_dir().map_err(|e| format!("No current folder: {e}."))?;
    Ok(here.join(given).to_string_lossy().into_owned())
}

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["pin", id] => Ok(Plan::Call(ops::OUTPUTS_PIN, json!({"id": id}))),
        ["remove", id] => {
            let mut body = json!({"id": id, "consent": consent_of(scanned)});
            if scanned.flags.dry_run {
                body["dryRun"] = json!(true);
            }
            Ok(Plan::Card(ops::OUTPUTS_REMOVE, body))
        }
        [id] => {
            let mut args = json!({"id": id});
            if let Some(path) = scanned.one("save") {
                args["save"] = json!(absolute(path)?);
            }
            if let Some(max) = number(scanned, "max-bytes", USAGE)? {
                args["maxBytes"] = json!(max);
            }
            Ok(Plan::Call(ops::OUTPUTS_GET, args))
        }
        _ => Err(USAGE.to_string()),
    }
}

pub fn list_plan(scanned: &Scanned) -> Result<Plan, String> {
    if !scanned.words.is_empty() {
        return Err(USAGE.to_string());
    }
    Ok(Plan::Call(
        ops::OUTPUTS_LIST,
        filters(json!({}), scanned, USAGE)?,
    ))
}

pub fn work_plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["outputs", item] => Ok(Plan::Call(
            ops::WORK_OUTPUTS,
            filters(json!({"id": item}), scanned, WORK_USAGE)?,
        )),
        ["output", "add", item, path] => {
            let kind = scanned
                .one("kind")
                .ok_or_else(|| format!("Say the kind with --kind.\n{WORK_USAGE}"))?;
            Ok(Plan::Call(
                ops::WORK_OUTPUT_ADD,
                json!({"id": item, "path": absolute(path)?, "kind": kind}),
            ))
        }
        _ => Err(WORK_USAGE.to_string()),
    }
}

fn removed_line(reply: &Value) -> String {
    let id = reply
        .pointer("/request/change/id")
        .or_else(|| reply.pointer("/change/id"))
        .and_then(Value::as_str)
        .unwrap_or("the output");
    format!("Done: removed {id} (the user said yes).")
}

fn run_with(raw: &[String], usage: &str, plan: impl Fn(&Scanned) -> Result<Plan, String>) -> i32 {
    let json = contract::wants_json(raw);
    let scanned = match scan(raw, usage, &OWN) {
        Ok(s) => s,
        Err(m) if m == usage && raw.iter().any(|a| a == "--help" || a == "-h") => {
            return crate::machines_cli::print_help(&m);
        }
        Err(m) => return Failure::usage(m).report(json),
    };
    match plan(&scanned) {
        Ok(Plan::Call(op, args)) => crate::machines_cli::read(&scanned, op, args),
        Ok(Plan::Card(op, body)) => {
            through_card(op, body, &scanned, usage, |reply, _| removed_line(reply))
        }
        Err(m) => Failure::usage(m).report(json),
    }
}

pub fn run(args: &[String]) -> i32 {
    run_with(args, USAGE, plan)
}

pub fn run_list(args: &[String]) -> i32 {
    run_with(args, USAGE, list_plan)
}

pub fn run_work(args: &[String]) -> i32 {
    run_with(args, WORK_USAGE, work_plan)
}

#[cfg(test)]
#[path = "outputs_cli_tests.rs"]
mod tests;
