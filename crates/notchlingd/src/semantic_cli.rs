use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};

pub const USAGE: &str = "Usage: notchling semantic download <model> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]";
pub const SET_USAGE: &str = "Usage: notchling semantic set [--search on|off] [--paused on|off] [--range 14d|30d|all] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]";
pub const REMOVE_USAGE: &str = "Usage: notchling semantic remove <model> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]";
pub const CANCEL_USAGE: &str =
    "Usage: notchling semantic cancel <model> [--reason <text>] [--dry-run] [--json]";
pub const REFRESH_USAGE: &str =
    "Usage: notchling semantic refresh [--reason <text>] [--dry-run] [--json]";
pub const VERBS: [&str; 4] = ["set", "remove", "cancel", "refresh"];
const SET_OWN: [&str; 3] = ["--search", "--paused", "--range"];

fn on_off(text: Option<&str>) -> Result<Option<bool>, String> {
    match text {
        None => Ok(None),
        Some("on") => Ok(Some(true)),
        Some("off") => Ok(Some(false)),
        Some(_) => Err(SET_USAGE.to_string()),
    }
}

fn body_of(scanned: &Scanned, mut body: Value) -> Value {
    body["consent"] = consent_of(scanned);
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    body
}

pub fn set_body(scanned: &Scanned) -> Result<Value, String> {
    if !scanned.words.is_empty() {
        return Err(SET_USAGE.to_string());
    }
    let mut body = json!({});
    if let Some(on) = on_off(scanned.one("search"))? {
        body["on"] = json!(on);
    }
    if let Some(paused) = on_off(scanned.one("paused"))? {
        body["paused"] = json!(paused);
    }
    match scanned.one("range") {
        None => {}
        Some(r @ ("14d" | "30d" | "all")) => body["range"] = json!(r),
        Some(_) => return Err(SET_USAGE.to_string()),
    }
    if body.as_object().is_some_and(|m| m.is_empty()) {
        return Err(SET_USAGE.to_string());
    }
    Ok(body_of(scanned, body))
}

fn model_body(scanned: &Scanned, usage: &str) -> Result<Value, String> {
    match scanned.words.as_slice() {
        [model] => Ok(body_of(scanned, json!({"model": model}))),
        _ => Err(usage.to_string()),
    }
}

pub fn request_of(verb: &str, scanned: &Scanned) -> Result<(&'static str, Value), String> {
    match verb {
        "set" => Ok((ops::EMBED_REQUEST_SETTINGS, set_body(scanned)?)),
        "remove" => Ok((
            ops::EMBED_REQUEST_REMOVE,
            model_body(scanned, REMOVE_USAGE)?,
        )),
        "cancel" => Ok((
            ops::EMBED_REQUEST_CANCEL,
            model_body(scanned, CANCEL_USAGE)?,
        )),
        _ if scanned.words.is_empty() => {
            Ok((ops::EMBED_REQUEST_REFRESH, body_of(scanned, json!({}))))
        }
        _ => Err(REFRESH_USAGE.to_string()),
    }
}

fn usage_of(verb: &str) -> &'static str {
    match verb {
        "set" => SET_USAGE,
        "remove" => REMOVE_USAGE,
        "cancel" => CANCEL_USAGE,
        _ => REFRESH_USAGE,
    }
}

fn word(value: &Value, yes: &'static str, no: &'static str) -> &'static str {
    if value.as_bool() == Some(true) {
        yes
    } else {
        no
    }
}

fn change_text(c: &Value) -> String {
    match c["field"].as_str() {
        Some("on") => format!(
            "Semantic Search {} → {}",
            word(&c["from"], "on", "off"),
            word(&c["to"], "on", "off")
        ),
        Some("paused") => format!(
            "indexing {} → {}",
            word(&c["from"], "paused", "running"),
            word(&c["to"], "paused", "running")
        ),
        _ => format!(
            "range {} → {}",
            c["from"].as_str().unwrap_or("?"),
            c["to"].as_str().unwrap_or("?")
        ),
    }
}

pub fn changes_line(changes: &Value) -> String {
    let parts: Vec<String> = changes
        .as_array()
        .into_iter()
        .flatten()
        .map(change_text)
        .collect();
    parts.join(", ")
}

pub fn done_of(verb: &str, reply: &Value, free: bool) -> String {
    let request = reply.get("request").unwrap_or(reply);
    match verb {
        "set" if free => format!(
            "Done: {} (no card: it only narrows).",
            changes_line(&reply["changes"])
        ),
        "set" => format!(
            "Done: {} (the user said yes).",
            changes_line(&request["result"]["changes"])
        ),
        "remove" => {
            let model = request
                .pointer("/result/model")
                .and_then(Value::as_str)
                .unwrap_or("the model");
            format!("Done: {model} is removed from this Mac (the user said yes).")
        }
        "cancel" if reply["cancelled"] == json!(false) => {
            let model = reply["model"].as_str().unwrap_or("the model");
            format!("Done: nothing was downloading for {model}, so nothing was cancelled.")
        }
        "cancel" => {
            let model = reply["model"].as_str().unwrap_or("the model");
            format!("Done: the download of {model} is cancelled.")
        }
        _ if reply["state"] == json!("waiting") => {
            let minutes = (reply["retryAfterMs"].as_i64().unwrap_or(0) + 59_999) / 60_000;
            format!("Not yet: this Mac's meaning index was refreshed in the last 10 minutes. It can refresh again in {minutes} min.")
        }
        _ => "Done: this Mac's meaning index is refreshing.".to_string(),
    }
}

pub fn run(verb: &str, args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let usage = usage_of(verb);
    let own: &[&str] = if verb == "set" { &SET_OWN } else { &[] };
    let scanned = match scan(args, usage, own) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let (op, body) = match request_of(verb, &scanned) {
        Ok(found) => found,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(op, body, &scanned, usage, |reply, free| {
        done_of(verb, reply, free)
    })
}

pub fn request(scanned: &Scanned) -> Result<(&'static str, Value), String> {
    let model = match scanned.words.as_slice() {
        [model] => model.as_str(),
        _ => return Err(USAGE.to_string()),
    };
    let mut body = json!({"model": model, "consent": consent_of(scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((ops::EMBED_REQUEST, body))
}

pub fn done_line(request: &Value) -> String {
    let model = request
        .pointer("/result/model")
        .and_then(Value::as_str)
        .unwrap_or("the model");
    format!("Done: {model} is downloading (the user said yes). It finishes in the background.")
}

pub fn download(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, USAGE, &[]) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let (op, body) = match request(&scanned) {
        Ok(found) => found,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(op, body, &scanned, USAGE, |reply, _| {
        done_line(reply.get("request").unwrap_or(reply))
    })
}

#[cfg(test)]
#[path = "semantic_cli_tests.rs"]
mod tests;
