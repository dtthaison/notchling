use crate::bots_cli::Plan;
use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::json;

pub const USAGE: &str = "Usage: notchling github app [--org <organization>]\n       notchling github app check [--org <organization>]\n       notchling github permissions [--org <organization>]\n       notchling github poll [--project <project>]\n       notchling github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>]\n       Create Bot, Use Existing Bot and Forget Bot run in the app: Accounts \u{203a} GitHub; a request asks the user on an Inbox card; every command takes [--json]";

pub const OWN: [&str; 4] = ["--org", "--features", "--project", "--vault-key"];

const DONE: &str = "Done: the user finished the GitHub bot request.";

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    let mut args = json!({});
    if let Some(org) = scanned.one("org") {
        args["org"] = json!(org);
    }
    match words.as_slice() {
        ["app"] => Ok(Plan::Call(ops::GITHUB_APP_GET, args)),
        ["app", "check"] => Ok(Plan::Call(ops::GITHUB_APP_CHECK, args)),
        ["permissions"] => Ok(Plan::Call(ops::GITHUB_PERMISSIONS, args)),
        ["poll"] => {
            let mut args = json!({});
            if let Some(project) = scanned.one("project") {
                args["project"] = json!(project);
            }
            Ok(Plan::Call(ops::GITHUB_POLL_NOW, args))
        }
        ["app", "request", action @ ("create" | "link" | "forget")] => {
            if let Some(list) = scanned.one("features").filter(|_| *action == "create") {
                args["features"] = json!(list);
            }
            match scanned.one("vault-key") {
                None => {}
                Some("keep") if *action == "forget" => args["keepKey"] = json!(true),
                Some("remove") if *action == "forget" => args["keepKey"] = json!(false),
                Some(_) => return Err(USAGE.to_string()),
            }
            Ok(Plan::Card(
                ops::GITHUB_APP_REQUEST,
                json!({"action": action, "args": args, "consent": consent_of(scanned)}),
            ))
        }
        _ => Err(USAGE.to_string()),
    }
}

pub fn run(raw: &[String]) -> i32 {
    let json = contract::wants_json(raw);
    let scanned = match scan(raw, USAGE, &OWN) {
        Ok(s) => s,
        Err(m) if raw.iter().any(|a| a == "--help" || a == "-h") => {
            return crate::machines_cli::print_help(&m);
        }
        Err(m) => return Failure::usage(m).report(json),
    };
    match plan(&scanned) {
        Ok(Plan::Call(op, args)) => crate::machines_cli::read(&scanned, op, args),
        Ok(Plan::Card(op, body)) => {
            through_card(op, body, &scanned, USAGE, |_, _| DONE.to_string())
        }
        Err(m) => Failure::usage(m).report(json),
    }
}

#[cfg(test)]
#[path = "github_cli_tests.rs"]
mod tests;
