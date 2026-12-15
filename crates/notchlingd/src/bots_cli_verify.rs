use crate::jobs_cli::Scanned;
use serde_json::{json, Map, Value};

pub fn settings_args(scanned: &Scanned) -> Option<Value> {
    let mut args = Map::new();
    if let Some(project) = scanned.one("project") {
        args.insert("project".into(), json!(project));
    }
    if let Some(post) = scanned.one("post") {
        args.insert("post".into(), json!(post));
    }
    if let Some(on) = scanned.one("reproduce-on") {
        args.insert("reproduceOn".into(), json!(on));
    }
    if let Some(auto) = scanned.one("auto-queue") {
        let on = match auto {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        args.insert("autoQueue".into(), json!(on));
    }
    let mut caps = Map::new();
    for cap in scanned.all("cap") {
        let (kind, n) = cap.split_once('=')?;
        caps.insert(
            kind.trim().to_string(),
            json!(n.trim().parse::<u32>().ok()?),
        );
    }
    if !caps.is_empty() {
        args.insert("caps".into(), Value::Object(caps));
    }
    if let Some(trusted) = scanned.one("trusted") {
        let names: Vec<&str> = trusted
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect();
        args.insert("trusted".into(), json!(names));
    }
    Some(Value::Object(args))
}

pub fn review_settings_args(scanned: &Scanned, project: &str) -> Option<Value> {
    let mut args = json!({"project": project});
    if let Some(every) = scanned.one("every") {
        args["everyMinutes"] = json!(every.parse::<u32>().ok()?);
    }
    if let Some(post) = scanned.one("post") {
        args["post"] = json!(match post {
            "on" => true,
            "off" => false,
            _ => return None,
        });
    }
    if let Some(file) = scanned.one("rules-file") {
        args["rulesFile"] = json!(file);
    }
    Some(args)
}

pub fn issue_args(scanned: &Scanned, n: &str) -> Option<Value> {
    let number = n.parse::<u64>().ok().filter(|n| *n > 0)?;
    let mut args = json!({"number": number});
    if let Some(project) = scanned.one("project") {
        args["project"] = json!(project);
    }
    Some(args)
}

#[cfg(test)]
#[path = "bots_cli_verify_tests.rs"]
mod tests;
