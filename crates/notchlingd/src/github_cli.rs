use crate::bots_cli::{run_plan, Plan};
use crate::jobs_cli::Scanned;
use notchling_local_api::ops;
use serde_json::json;

pub const USAGE: &str = "Usage: notchling github app [--org <organization>]\n       notchling github app check [--org <organization>]\n       notchling github permissions [--org <organization>]\n       Create Bot, Use Existing Bot and Forget Bot are in the app: Accounts › Organization › GitHub; every command takes [--json]";

pub const OWN: [&str; 1] = ["--org"];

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
        _ => Err(USAGE.to_string()),
    }
}

pub fn run(args: &[String]) -> i32 {
    run_plan(args, USAGE, &OWN, plan)
}

#[cfg(test)]
#[path = "github_cli_tests.rs"]
mod tests;
