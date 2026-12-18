use crate::bots_cli::{build_card, project, Plan, USAGE};
use crate::jobs_cli::Scanned;
use notchling_local_api::ops;
use serde_json::{json, Value};

fn publish_of(scanned: &Scanned) -> Result<Option<Vec<&str>>, String> {
    let Some(text) = scanned.one("publish") else {
        return Ok(None);
    };
    let list: Vec<&str> = text
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect();
    if list.is_empty() {
        return Err(format!(
            "--publish takes publish actions, like push.\n{USAGE}"
        ));
    }
    Ok(Some(list))
}

pub(crate) fn grant(scanned: &Scanned, bot: &str) -> Result<Plan, String> {
    let mut powers = json!({});
    if let Some(list) = publish_of(scanned)? {
        powers["publish"] = json!(list);
    }
    if scanned.one("no-checks").is_some() {
        powers["checks"] = json!(false);
    }
    Ok(build_card(
        scanned,
        ops::BOTS_GRANT_REQUEST,
        json!({"bot": bot, "project": project(scanned)?, "powers": powers}),
    ))
}

pub(crate) fn renew(scanned: &Scanned, bot: &str) -> Result<Plan, String> {
    Ok(build_card(
        scanned,
        ops::BOTS_RENEW_REQUEST,
        json!({"bot": bot, "project": project(scanned)?}),
    ))
}

pub(crate) fn shortcut(scanned: &Scanned, on: &str) -> Result<Plan, String> {
    Ok(build_card(
        scanned,
        ops::PROJECTS_SET,
        json!({"project": project(scanned)?, "planShortcut": on == "on"}),
    ))
}

pub(crate) fn done_line(request: &Value) -> Option<String> {
    let op = request.pointer("/request/op").and_then(Value::as_str)?;
    match op {
        ops::BOTS_GRANT_REQUEST => {
            Some("Done: the Builder may work on the project (the user said yes).".into())
        }
        ops::PROJECTS_SET => Some("Done: the plan shortcut is changed (the user said yes).".into()),
        ops::BOTS_RENEW_REQUEST => {
            Some("Done: the bot's grant is renewed (the user said yes).".into())
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "bots_cli_build_tests.rs"]
mod tests;
