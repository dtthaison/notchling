use crate::bots_cli::{run_plan, Plan};
use crate::jobs_cli::Scanned;
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling work list [--project <project>] [--state <state>]\n       notchling work show <id>\n       notchling work propose --project <project> --title <text> --kind <kind> --dedupe <key> [--parent <id>] [--why <text>] [--bot <bot>]\n       notchling work task add <id> <title> [--run <run id>]\n       notchling work task update <id> <task> [--status todo|doing|done|skipped] [--title <text>] [--run <run id>]\n       notchling work note <id> <text>\n       notchling work report <id> pass|issues|blocked [--summary <text>] [--run <run id>]\n       notchling work approve|reject|stop|retry <id>\n       notchling work park <id> [--until <ms>]\n       notchling work priority <id> high|normal|low\n       notchling work steer <id> <text>\n       approve, reject, park, stop, retry, priority and steer are the app's; every command takes [--json]";

pub const OWN: [&str; 12] = [
    "--project",
    "--state",
    "--title",
    "--kind",
    "--dedupe",
    "--parent",
    "--why",
    "--bot",
    "--run",
    "--status",
    "--summary",
    "--until",
];

fn with(mut args: Value, scanned: &Scanned, name: &str, key: &str) -> Value {
    if let Some(v) = scanned.one(name) {
        args[key] = json!(v);
    }
    args
}

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let need = |name: &str| {
        scanned
            .one(name)
            .ok_or_else(|| format!("Say --{name}.\n{USAGE}"))
    };
    let call = |op, args| Ok(Plan::Call(op, args));
    match words.as_slice() {
        ["list"] => call(
            ops::WORK_LIST,
            with(
                with(json!({}), scanned, "project", "project"),
                scanned,
                "state",
                "state",
            ),
        ),
        ["show", id] => call(ops::WORK_GET, json!({"id": id})),
        ["propose"] => {
            let args = json!({"project": need("project")?, "title": need("title")?,
                "kind": need("kind")?, "dedupeKey": need("dedupe")?});
            let args = with(args, scanned, "parent", "parent");
            let args = with(args, scanned, "why", "why");
            call(ops::WORK_PROPOSE, with(args, scanned, "bot", "bot"))
        }
        ["task", "add", id, title] => call(
            ops::WORK_TASK_ADD,
            with(json!({"id": id, "title": title}), scanned, "run", "run"),
        ),
        ["task", "update", id, task] => {
            let args = json!({"id": id, "task": task});
            let args = with(args, scanned, "status", "status");
            let args = with(args, scanned, "title", "title");
            call(ops::WORK_TASK_UPDATE, with(args, scanned, "run", "run"))
        }
        ["note", id, text] => call(ops::WORK_NOTE, json!({"id": id, "text": text})),
        ["report", id, outcome] => {
            let args = json!({"id": id, "outcome": outcome});
            let args = with(args, scanned, "summary", "summary");
            call(ops::WORK_REPORT, with(args, scanned, "run", "run"))
        }
        ["approve", id] => call(ops::WORK_APPROVE, json!({"id": id})),
        ["reject", id] => call(ops::WORK_REJECT, json!({"id": id})),
        ["stop", id] => call(ops::WORK_STOP, json!({"id": id})),
        ["retry", id] => call(ops::WORK_RETRY, json!({"id": id})),
        ["park", id] => {
            let mut args = json!({"id": id});
            if let Some(until) = scanned.one("until") {
                let ms = until
                    .parse::<i64>()
                    .map_err(|_| format!("--until takes milliseconds.\n{USAGE}"))?;
                args["until"] = json!(ms);
            }
            call(ops::WORK_PARK, args)
        }
        ["priority", id, level] => {
            call(ops::WORK_PRIORITY_SET, json!({"id": id, "priority": level}))
        }
        ["steer", id, text] => call(ops::WORK_STEER, json!({"id": id, "text": text})),
        _ => Err(USAGE.to_string()),
    }
}

pub fn run(args: &[String]) -> i32 {
    run_plan(args, USAGE, &OWN, plan)
}

#[cfg(test)]
#[path = "work_cli_tests.rs"]
mod tests;
