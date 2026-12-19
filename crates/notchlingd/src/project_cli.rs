use crate::bots_cli::{run_plan, Plan};
use crate::checks_asks::rules::is_hard;
use crate::jobs_cli::{consent_of, Scanned};
use notchling_engine::checks::rules::Rule;
use notchling_engine::delivery::autonomy::Level;
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling project list\n       notchling project show <project>\n       notchling project set <project> [--priority high|normal|low] [--level active|review_only|watch|off] [--paused true|false] [--repo owner/name] [--root /absolute/path]\n       notchling project rules <project>\n       notchling project rules set <project> proven|person|grader|doors|corrections|1-5 on|off [--reason <text>] [--key <text>] [--no-wait] [--timeout <seconds>] [--dry-run]\n       notchling project autonomy [ask|tiered|full] [--project owner/repo] [--reason <text>] [--key <text>] [--no-wait] [--timeout <seconds>] [--dry-run]\n       set changes priority, level and pause in the app only; with only --repo and --root it asks on a card [--reason <text>] [--no-wait] [--timeout <seconds>] [--dry-run]\n       rules set turns Gate on Stop or the mistake log on in your own project at once; anything else asks on a card. Agents never merge, deploy or touch production: that rule has no switch.\n       autonomy reads the level; with a level it lowers it at once, or asks on a card to raise it. Every command takes [--json]";

pub const OWN: [&str; 6] = [
    "--priority",
    "--level",
    "--paused",
    "--repo",
    "--root",
    "--project",
];

fn autonomy(scanned: &Scanned, level: Option<&str>) -> Result<Plan, String> {
    let mut body = json!({});
    if let Some(project) = scanned.one("project") {
        body["project"] = json!(project);
    }
    let Some(level) = level else {
        return Ok(Plan::Call(ops::PROJECTS_AUTONOMY, body));
    };
    let level =
        Level::parse(level).ok_or_else(|| format!("A level is ask, tiered or full.\n{USAGE}"))?;
    body["level"] = json!(level.as_str());
    body["consent"] = consent_of(scanned);
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(Plan::Card(ops::PROJECTS_AUTONOMY_REQUEST_SET, body))
}

fn rules_set(scanned: &Scanned, project: &str, rule: &str, on: &str) -> Result<Plan, String> {
    let on = match on {
        "on" | "true" => true,
        "off" | "false" => false,
        _ => return Err(format!("A rule is turned on or off.\n{USAGE}")),
    };
    let Some(rule) = Rule::parse(rule) else {
        if is_hard(rule) {
            return Err(crate::checks_asks::rules::HARD.to_string());
        }
        return Err(format!(
            "There is no rule {rule}: use proven, person, grader, doors or corrections (or 1 to 5).\n{USAGE}"
        ));
    };
    let mut body: Value = json!({
        "project": project,
        "rule": rule.id(),
        "on": on,
        "consent": consent_of(scanned),
    });
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(Plan::Card(ops::PROJECTS_RULES_REQUEST_SET, body))
}

pub fn plan(scanned: &Scanned) -> Result<Plan, String> {
    let words: Vec<&str> = scanned.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["list"] => Ok(Plan::Call(ops::PROJECTS_LIST, json!({}))),
        ["show", project] => Ok(Plan::Call(ops::PROJECTS_GET, json!({"project": project}))),
        ["rules", project] => Ok(Plan::Call(ops::PROJECTS_RULES, json!({"project": project}))),
        ["rules", "set", project, rule, on] => rules_set(scanned, project, rule, on),
        ["autonomy"] => autonomy(scanned, None),
        ["autonomy", level] => autonomy(scanned, Some(level)),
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
