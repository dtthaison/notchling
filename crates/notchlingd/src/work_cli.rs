use crate::bots_cli::{run_plan, Plan};
use crate::jobs_cli::{consent_of, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Read;

pub const USAGE: &str = "Usage: notchling work list [--project <project>] [--state <state>] [--parent <id>] [--limit <n>] [--before <cursor>]\n       notchling work proof <id>\n       notchling work cost <id>\n       notchling work mine [--project <project>]\n       notchling work show <id> [--after <n>] [--limit <n>]\n       notchling work propose --project <project> --title <text> --kind bug|feature|docs|chore --key <text> [--why <text>] [--where <path,path>] [--link <type:ref>] [--subject <type:ref>] [--parent <id>]\n       notchling work task add <id> <title>\n       notchling work task update|set <id> <task> [--status todo|doing|done|skipped] [--title <text>]\n       notchling work note <id> <text>\n       notchling work report <id> pass|issues|blocked [--summary <text>] [--result <path>|-] [--question <text>] [--choices <a,b>]\n       notchling work stop|park <id> [--until <ms>]\n       notchling work approve|reject|retry <id>\n       notchling work priority <id> high|normal|low\n       notchling work steer <id> <text> --key <text> [--for next|<bot>]\n       notchling work answer <id> <text> --key <text>\n       approve, reject, retry, priority and steer ask the user on a card unless the item is yours to change; answer is the app's; notchling work outputs <id> and notchling work output add <id> <path> --kind <kind> are the outputs commands; every command takes [--json]; the ones that ask also take [--reason <text>] [--no-wait] [--timeout <seconds>] [--dry-run]";

pub const OWN: [&str; 19] = [
    "--project",
    "--state",
    "--title",
    "--kind",
    "--parent",
    "--why",
    "--status",
    "--summary",
    "--until",
    "--where",
    "--link",
    "--subject",
    "--limit",
    "--before",
    "--after",
    "--for",
    "--result",
    "--question",
    "--choices",
];

fn with(mut args: Value, scanned: &Scanned, name: &str, key: &str) -> Value {
    if let Some(v) = scanned.one(name) {
        args[key] = json!(v);
    }
    args
}

fn number(scanned: &Scanned, name: &str) -> Result<Option<i64>, String> {
    match scanned.one(name) {
        Some(text) => text
            .parse::<i64>()
            .map(Some)
            .map_err(|_| format!("--{name} takes a number.\n{USAGE}")),
        None => Ok(None),
    }
}

fn pair(text: &str, what: &str) -> Result<Value, String> {
    match text.split_once(':') {
        Some((kind, reference)) if !kind.is_empty() && !reference.is_empty() => {
            Ok(json!({"type": kind, "ref": reference}))
        }
        _ => Err(format!(
            "--{what} takes <type>:<ref>, like issue:12.\n{USAGE}"
        )),
    }
}

fn propose(scanned: &Scanned) -> Result<Plan, String> {
    let need = |name: &str| {
        scanned
            .one(name)
            .ok_or_else(|| format!("Say --{name}.\n{USAGE}"))
    };
    let key = scanned
        .flags
        .key
        .as_deref()
        .ok_or_else(|| format!("Say --key.\n{USAGE}"))?;
    let mut args = json!({"project": need("project")?, "title": need("title")?,
        "kind": need("kind")?, "key": key});
    args = with(args, scanned, "parent", "parent");
    args = with(args, scanned, "why", "why");
    if let Some(paths) = scanned.one("where") {
        let list: Vec<&str> = paths
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        args["where"] = json!(list);
    }
    if let Some(subject) = scanned.one("subject") {
        args["subject"] = pair(subject, "subject")?;
    }
    let mut links = Vec::new();
    for (name, value) in &scanned.values {
        if name == "link" {
            links.push(pair(value, "link")?);
        }
    }
    if !links.is_empty() {
        args["links"] = json!(links);
    }
    Ok(Plan::Call(ops::WORK_PROPOSE, args))
}

fn report(scanned: &Scanned, id: &str, outcome: &str) -> Result<Plan, String> {
    let mut args = json!({"id": id, "outcome": outcome});
    args = with(args, scanned, "summary", "summary");
    args = with(args, scanned, "question", "question");
    if let Some(choices) = scanned.one("choices") {
        let list: Vec<&str> = choices.split(',').map(str::trim).collect();
        args["choices"] = json!(list);
    }
    match scanned.one("result") {
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|e| format!("Could not read the result: {e}"))?;
            args["data"] = serde_json::from_str(&text)
                .map_err(|_| format!("The result on standard input is not JSON.\n{USAGE}"))?;
        }
        Some(path) => args["result"] = json!(path),
        None => {}
    }
    Ok(Plan::Call(ops::WORK_REPORT, args))
}

fn card(scanned: &Scanned, op: &'static str, mut body: Value) -> Plan {
    body["consent"] = consent_of(scanned);
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Plan::Card(op, body)
}

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let call = |op, args| Ok(Plan::Call(op, args));
    match words.as_slice() {
        ["list"] | ["mine"] => {
            let mut args = with(json!({}), scanned, "project", "project");
            args = with(args, scanned, "state", "state");
            args = with(args, scanned, "parent", "parent");
            args = with(args, scanned, "before", "before");
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            if words[0] == "mine" {
                args["mine"] = json!(true);
            }
            call(ops::WORK_LIST, args)
        }
        ["show", id] => {
            let mut args = json!({"id": id});
            if let Some(after) = number(scanned, "after")? {
                args["after"] = json!(after);
            }
            if let Some(limit) = number(scanned, "limit")? {
                args["limit"] = json!(limit);
            }
            call(ops::WORK_GET, args)
        }
        ["proof", id] => call(ops::WORK_PROOF, json!({"id": id})),
        ["cost", id] => call(ops::WORK_COST, json!({"id": id})),
        ["propose"] => propose(scanned),
        ["task", "add", id, title] => call(ops::WORK_TASK_ADD, json!({"id": id, "title": title})),
        ["task", "update" | "set", id, task] => {
            let args = json!({"id": id, "task": task});
            let args = with(args, scanned, "status", "status");
            let args = with(args, scanned, "title", "title");
            call(ops::WORK_TASK_UPDATE, args)
        }
        ["note", id, text] => call(ops::WORK_NOTE, json!({"id": id, "text": text})),
        ["report", id, outcome] => report(scanned, id, outcome),
        ["stop", id] => call(ops::WORK_STOP, json!({"id": id})),
        ["park", id] => {
            let mut args = json!({"id": id});
            if let Some(ms) = number(scanned, "until")? {
                args["until"] = json!(ms);
            }
            call(ops::WORK_PARK, args)
        }
        ["approve", id] => Ok(card(scanned, ops::WORK_APPROVE, json!({"id": id}))),
        ["reject", id] => Ok(card(scanned, ops::WORK_REJECT, json!({"id": id}))),
        ["retry", id] => Ok(card(scanned, ops::WORK_RETRY, json!({"id": id}))),
        ["priority", id, level] => Ok(card(
            scanned,
            ops::WORK_PRIORITY_SET,
            json!({"id": id, "priority": level}),
        )),
        ["steer" | "answer", id, text] => {
            let key = scanned
                .flags
                .key
                .as_deref()
                .ok_or_else(|| format!("Say --key.\n{USAGE}"))?;
            let mut body = json!({"id": id, "text": text, "key": key});
            body = with(body, scanned, "for", "for");
            if words[0] == "answer" {
                body["answer"] = json!(true);
            }
            Ok(card(scanned, ops::WORK_STEER, body))
        }
        _ => Err(USAGE.to_string()),
    }
}

pub fn run(args: &[String]) -> i32 {
    if matches!(args.first().map(String::as_str), Some("outputs" | "output")) {
        return crate::outputs_cli::run_work(args);
    }
    run_plan(args, USAGE, &OWN, plan)
}

#[cfg(test)]
#[path = "work_cli_tests.rs"]
mod tests;
