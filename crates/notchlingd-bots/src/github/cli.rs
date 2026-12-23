use crate::bots_cli::{build_card, Plan};
use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::json;

pub const USAGE: &str = "Usage: notchling github app [--org <organization>]\n       notchling github app check [--org <organization>]\n       notchling github permissions [--org <organization>]\n       notchling github permissions <owner/repo>\n       notchling github permission <owner/repo> issues|comment|push|pr|merge|release on|off [--reason <text>] [--wait] [--dry-run]\n       notchling github repos [--org <organization>] [--limit <n>] [--cursor <n>]\n       notchling github grants [--org <organization>] [--limit <n>] [--cursor <n>]\n       notchling github enable <owner/repo> --bot reviewer|verifier [--off] [--wait] [--dry-run] [--reason <text>]\n       notchling github poll [--project <project>]\n       notchling github app request create|link|forget [--org <organization>] [--features <list>] [--vault-key keep|remove] [--reason <text>]\n       Create Bot, Use Existing Bot and Forget Bot run in the app: Accounts \u{203a} GitHub; a request asks the user on an Inbox card; every command takes [--json]";

pub const OWN: [&str; 7] = [
    "--org",
    "--features",
    "--project",
    "--vault-key",
    "--bot",
    "--limit",
    "--cursor",
];

const FLAGS: [&str; 1] = ["--off"];

const DONE: &str = "Done: the user finished the GitHub bot request.";
const ENABLED: &str = "Done: the user said yes and the bot is changed.";
const ALREADY: &str = "Nothing to change: the bot is already that way.";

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
        ["permissions", project] => Ok(Plan::Call(
            ops::DELIVERY_PERMISSION_LIST,
            json!({"project": project}),
        )),
        ["permission", project, name, "off"] => Ok(Plan::Call(
            ops::DELIVERY_PERMISSION_OFF,
            json!({"project": project, "name": name}),
        )),
        ["permission", project, name, "on"] => Ok(build_card(
            scanned,
            ops::DELIVERY_PERMISSION_ASK,
            json!({"project": project, "name": name}),
        )),
        ["repos"] | ["grants"] => {
            for key in ["limit", "cursor"] {
                if let Some(text) = scanned.one(key) {
                    args[key] = json!(text.parse::<u64>().map_err(|_| USAGE.to_string())?);
                }
            }
            let op = if words[0] == "repos" {
                ops::GITHUB_REPOS
            } else {
                ops::GITHUB_GRANTS
            };
            Ok(Plan::Call(op, args))
        }
        ["enable", repo] => {
            let bot = scanned
                .one("bot")
                .filter(|b| matches!(*b, "reviewer" | "verifier"))
                .ok_or_else(|| USAGE.to_string())?;
            let mut body = json!({"repo": repo, "bot": bot});
            if scanned.one("off").is_some() {
                body["off"] = json!(true);
            }
            Ok(build_card(scanned, ops::GITHUB_ENABLE, body))
        }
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
    let scanned = match scan_with_flags(raw, USAGE, &OWN, &FLAGS) {
        Ok(s) => s,
        Err(m) if raw.iter().any(|a| a == "--help" || a == "-h") => {
            return crate::machines_cli::print_help(&m);
        }
        Err(m) => return Failure::usage(m).report(json),
    };
    match plan(&scanned) {
        Ok(Plan::Call(op, args)) => crate::machines_cli::read(&scanned, op, args),
        Ok(Plan::Card(op, body)) => through_card(op, body, &scanned, USAGE, |_, free| {
            if op == ops::DELIVERY_PERMISSION_ASK {
                return if free {
                    notchling_locale::delivery::switch_nothing_to_change()
                } else {
                    notchling_locale::delivery::switch_done()
                }
                .to_string();
            }
            match (op == ops::GITHUB_ENABLE, free) {
                (true, true) => ALREADY,
                (true, false) => ENABLED,
                (false, _) => DONE,
            }
            .to_string()
        }),
        Err(m) => Failure::usage(m).report(json),
    }
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
