use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::time::Duration;

const NAMED: usize = 50;
pub const USAGE: &str = "Usage: notchling agent endpoint add <name> (--preset <preset> | --url <url>) [--vault-entry <entry>] [card options]\n       notchling agent endpoint update <name> [--preset <preset>] [--url <url>] [--vault-entry <entry>] [card options]\n       notchling agent endpoint remove <name> [card options]\n       notchling agent endpoint list [--json] [--socket <path>]\n       notchling agent endpoint test <name> [--model <model>] [--json] [--socket <path>]\n  card options: [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n  presets: ollama, lmstudio, openrouter, deepseek, minimax, custom\n  An API key is never a flag: save it in the Vault or add it in Notchling (Accounts), then pass --vault-entry <entry>.";
pub const NO_KEY: &str = "A command never takes an API key: save it in the Vault or add it in Notchling (Accounts), then pass --vault-entry <entry>.";

const KEY_FLAGS: [&str; 5] = ["--api-key", "--apikey", "--token", "--secret", "--password"];
const CALL_WAIT: Duration = Duration::from_secs(15);
const TEST_WAIT: Duration = Duration::from_secs(150);

pub fn refuses_key(args: &[String]) -> bool {
    args.iter().any(|arg| {
        KEY_FLAGS
            .iter()
            .any(|flag| arg == flag || arg.starts_with(&format!("{flag}=")))
    })
}

pub fn request(action: &str, scanned: &Scanned) -> Result<Value, String> {
    let name = match scanned.words.as_slice() {
        [name] => name.as_str(),
        _ => return Err(USAGE.to_string()),
    };
    if action == "add" && scanned.one("preset").is_none() && scanned.one("url").is_none() {
        return Err(format!("Give --preset or --url.\n{USAGE}"));
    }
    if action == "update"
        && scanned.one("preset").is_none()
        && scanned.one("url").is_none()
        && scanned.one("vault-entry").is_none()
    {
        return Err(format!(
            "Give --preset, --url or --vault-entry to change.\n{USAGE}"
        ));
    }
    let mut body = json!({"action": action, "name": name, "consent": consent_of(scanned)});
    for (flag, field) in [
        ("preset", "preset"),
        ("url", "url"),
        ("vault-entry", "vaultEntry"),
    ] {
        if let Some(value) = scanned.one(flag) {
            body[field] = json!(value);
        }
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(body)
}

pub fn done_line(action: &str, request: &Value) -> String {
    let name = request
        .pointer("/result/name")
        .and_then(Value::as_str)
        .unwrap_or("the endpoint");
    match action {
        "add" => format!("Done: endpoint {name} is added (the user said yes)."),
        "update" => format!("Done: endpoint {name} is updated (the user said yes)."),
        _ => format!("Done: endpoint {name} is removed (the user said yes)."),
    }
}

pub fn status_of(probe: &Value) -> String {
    if probe.is_null() {
        return "not tested".to_string();
    }
    if probe["reachable"] != json!(true) {
        return "not reachable".to_string();
    }
    let tools = probe["tools"].as_str().unwrap_or("unknown");
    let context = probe["context"].as_u64().map_or_else(
        || "context not reported".to_string(),
        |n| format!("context {n}"),
    );
    let state = if probe["ok"] == json!(true) {
        "ok"
    } else {
        "reachable, test failed"
    };
    format!("{state}, tools {tools}, {context}")
}

pub fn row_line(row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("-");
    let key = match row.get("entry").and_then(Value::as_str) {
        Some(entry) => format!("key in Vault entry {entry}"),
        None => "no key".to_string(),
    };
    format!(
        "{}  {}  {}  {}  {}",
        text("name"),
        text("preset"),
        text("url"),
        key,
        status_of(&row["probe"])
    )
}

pub fn report_lines(reply: &Value) -> Vec<String> {
    let name = reply["name"].as_str().unwrap_or("the endpoint");
    let probe = &reply["probe"];
    let mut lines = vec![format!("{name}: {}", status_of(probe))];
    if let Some(model) = probe["model"].as_str() {
        lines.push(format!("tested with {model}"));
    }
    if let Some(error) = probe["error"].as_str() {
        lines.push(error.to_string());
    }
    let models: Vec<&str> = reply["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !models.is_empty() {
        let more = match models.len().saturating_sub(NAMED) {
            0 => String::new(),
            n => format!(" and {n} more (--json lists them all)"),
        };
        let named = models[..models.len().min(NAMED)].join(", ");
        lines.push(format!("models: {named}{more}"));
    }
    let kept = probe["model"].as_str().filter(|model| {
        !models.contains(model)
            && reply["endpoint"]["models"]
                .as_array()
                .is_some_and(|all| all.iter().any(|m| m == model))
    });
    if let Some(model) = kept {
        lines.push(format!(
            "The endpoint's list leaves out {model}. Notchling keeps it, so a session can start on it."
        ));
    }
    lines
}

fn card(action: &'static str, args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, USAGE, own_for(action)) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let body = match request(action, &scanned) {
        Ok(body) => body,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(
        ops::AGENT_ENDPOINT_REQUEST,
        body,
        &scanned,
        USAGE,
        |reply, _| done_line(action, reply),
    )
}

fn own_for(action: &str) -> &'static [&'static str] {
    match action {
        "remove" => &[],
        _ => &["--preset", "--url", "--vault-entry"],
    }
}

fn list(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, USAGE, &[]) {
        Ok(s) if s.words.is_empty() => s,
        Ok(_) => return Failure::usage(USAGE.to_string()).report(json),
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, ops::AGENT_ENDPOINTS, json!({})) {
        Ok(reply) if json => {
            println!("{}", contract::pretty(&reply));
            contract::OK
        }
        Ok(reply) => {
            let rows = reply["endpoints"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!(
                    "No endpoints yet: notchling agent endpoint add <name> --preset <preset>."
                );
            }
            for row in &rows {
                println!("{}", row_line(row));
            }
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

fn test(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, USAGE, &["--model"]) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let name = match scanned.words.as_slice() {
        [name] => name.clone(),
        _ => return Failure::usage(USAGE.to_string()).report(json),
    };
    let mut body = json!({"name": name});
    if let Some(model) = scanned.one("model") {
        body["model"] = json!(model);
    }
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(TEST_WAIT);
    match contract::call(&mut client, ops::AGENT_ENDPOINT_TEST, body) {
        Ok(reply) => {
            if json {
                println!("{}", contract::pretty(&reply));
            } else {
                for line in report_lines(&reply) {
                    println!("{line}");
                }
            }
            if reply["probe"]["ok"] == json!(true) {
                contract::OK
            } else {
                contract::FAILED
            }
        }
        Err(failure) => failure.report(json),
    }
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    if refuses_key(args) {
        return Failure::usage(NO_KEY.to_string()).report(json);
    }
    let Some((verb, rest)) = args.split_first() else {
        return Failure::usage(USAGE.to_string()).report(json);
    };
    match verb.as_str() {
        "add" => card("add", rest),
        "update" => card("update", rest),
        "remove" => card("remove", rest),
        "list" => list(rest),
        "test" => test(rest),
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            contract::OK
        }
        _ => Failure::usage(USAGE.to_string()).report(json),
    }
}

#[cfg(test)]
#[path = "endpoint_cli_tests.rs"]
mod tests;
