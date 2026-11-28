use crate::bots_cli::{run_plan, Plan};
use crate::jobs_cli::{consent_of, Scanned};
use notchling_local_api::ops;
use serde_json::json;

pub const USAGE: &str = "Usage: notchling project list\n       notchling project show <project>\n       notchling project set <project> [--priority high|normal|low] [--level active|review_only|watch|off] [--paused true|false] [--repo owner/name] [--root /absolute/path]\n       set changes priority, level and pause in the app only; with only --repo and --root it asks on a card [--reason <text>] [--no-wait] [--timeout <seconds>] [--dry-run]; every command takes [--json]";

pub const OWN: [&str; 5] = ["--priority", "--level", "--paused", "--repo", "--root"];

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["list"] => Ok(Plan::Call(ops::PROJECTS_LIST, json!({}))),
        ["show", project] => Ok(Plan::Call(ops::PROJECTS_GET, json!({"project": project}))),
        ["set", project] => {
            let only_repository = (scanned.one("repo").is_some() || scanned.one("root").is_some())
                && ["priority", "level", "paused"]
                    .iter()
                    .all(|n| scanned.one(n).is_none());
            if only_repository {
                let mut body = json!({"project": project, "consent": consent_of(scanned)});
                for name in ["repo", "root"] {
                    if let Some(v) = scanned.one(name) {
                        body[name] = json!(v);
                    }
                }
                if scanned.flags.dry_run {
                    body["dryRun"] = json!(true);
                }
                return Ok(Plan::Card(ops::BOTS_PROPOSE, body));
            }
            let mut args = json!({"project": project});
            for name in ["priority", "level", "repo", "root"] {
                if let Some(v) = scanned.one(name) {
                    args[name] = json!(v);
                }
            }
            if let Some(v) = scanned.one("paused") {
                args["paused"] = json!(match v {
                    "true" => true,
                    "false" => false,
                    _ => return Err(format!("--paused takes true or false.\n{USAGE}")),
                });
            }
            Ok(Plan::Call(ops::PROJECTS_SET, args))
        }
        _ => Err(USAGE.to_string()),
    }
}

pub fn run(args: &[String]) -> i32 {
    run_plan(args, USAGE, &OWN, plan)
}

#[cfg(test)]
#[path = "project_cli_tests.rs"]
mod tests;
