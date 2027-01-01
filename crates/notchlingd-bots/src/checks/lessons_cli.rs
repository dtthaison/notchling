use crate::contract::{self, Failure};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks lessons [<path>] [--json] [--socket <path>]\n       notchling checks lesson off <id> [<path>] --reason <text> [--json] [--socket <path>]\n       notchling checks lesson on <id> [<path>] [--json] [--socket <path>]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub op: &'static str,
    pub body: Value,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

fn usage() -> String {
    USAGE.to_string()
}

pub fn parse(list: bool, args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter();
    let mut body = json!({});
    let on = match list {
        true => None,
        false => match rest.next().map(String::as_str) {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => return Err(usage()),
        },
    };
    let mut json_out = false;
    let mut socket = None;
    let mut words = Vec::new();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(usage);
        match arg.as_str() {
            "--json" => json_out = true,
            "--socket" => socket = Some(PathBuf::from(value()?)),
            "--reason" if on == Some(false) => body["reason"] = json!(value()?),
            flag if flag.starts_with("--") => return Err(usage()),
            word => words.push(word.to_string()),
        }
    }
    let mut words = words.into_iter();
    if let Some(on) = on {
        body["on"] = json!(on);
        body["lesson"] = json!(words.next().ok_or_else(usage)?);
    }
    let path = match words.next() {
        Some(word) => cwd.join(word),
        None => cwd.to_path_buf(),
    };
    let unsaid = on == Some(false) && body.get("reason").is_none();
    if unsaid || words.next().is_some() {
        return Err(usage());
    }
    body["path"] = json!(path.display().to_string());
    Ok(Args {
        op: match list {
            true => ops::CHECKS_LESSONS_LIST,
            false => ops::CHECKS_LESSONS_SET,
        },
        body,
        json: json_out,
        socket,
    })
}

fn state_of(lesson: &Value) -> (u8, &'static str) {
    match lesson["state"].as_str() {
        Some("off") => (0, t::settings::checks_lessons_off()),
        Some("offered") => (1, t::settings::checks_lessons_offered()),
        Some("on") => (3, t::settings::checks_lessons_on()),
        _ => (2, t::settings::checks_lessons_unknown()),
    }
}

fn line(lesson: &Value) -> String {
    let at_work = lesson["job"].as_str().and_then(|job| match job {
        "running" => Some(t::settings::checks_upgrades_running()),
        "waiting" => Some(t::settings::checks_upgrades_waiting()),
        "filled" => Some(t::settings::checks_upgrades_filled()),
        _ => None,
    });
    let off = lesson["reason"].as_str();
    let was = lesson["was"]["reason"].as_str();
    let more = [
        at_work.map(str::to_string),
        off.map(t::settings::checks_lessons_off_because),
        was.map(t::settings::checks_lessons_was_off),
    ];
    let id = lesson["id"].as_str().unwrap_or("?");
    let title = lesson["title"].as_str().unwrap_or("?");
    [state_of(lesson).1, id, title]
        .into_iter()
        .map(str::to_string)
        .chain(more.into_iter().flatten())
        .collect::<Vec<_>>()
        .join("  ")
}

pub fn text_for(reply: &Value) -> String {
    if reply["lesson"].is_object() {
        return line(&reply["lesson"]);
    }
    let mut lessons: Vec<&Value> = reply["lessons"].as_array().into_iter().flatten().collect();
    lessons.sort_by_key(|lesson| state_of(lesson).0);
    let unread = reply["unread"].as_str();
    let mut lines: Vec<String> = unread
        .map(t::settings::checks_lessons_unread)
        .into_iter()
        .collect();
    lines.extend(lessons.into_iter().map(line));
    if lines.is_empty() {
        return t::settings::checks_lessons_none().to_string();
    }
    lines.join("\n")
}

pub fn run(list: bool, args: &[String]) -> i32 {
    let json_out = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = match parse(list, args, &cwd) {
        Ok(parsed) => parsed,
        Err(said) => return Failure::usage(said).report(json_out),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(client) => client,
        Err(failure) => return failure.report(json_out),
    };
    match contract::call(&mut client, parsed.op, parsed.body) {
        Ok(reply) => {
            let shown = match parsed.json {
                true => contract::pretty(&reply),
                false => text_for(&reply),
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json_out),
    }
}

#[cfg(test)]
#[path = "lessons_cli_tests.rs"]
mod lessons_cli_tests;
