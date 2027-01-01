use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks lessons [<path>] [--json] [--socket <path>]\n       notchling checks lesson off <id> [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       notchling checks lesson on <id> [<path>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       off and on ask the user on a card";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub body: Value,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

fn usage() -> String {
    USAGE.to_string()
}

fn folder<'a>(mut words: impl Iterator<Item = &'a String>, cwd: &Path) -> Result<String, String> {
    let path = match words.next() {
        Some(word) => cwd.join(word),
        None => cwd.to_path_buf(),
    };
    match words.next() {
        Some(_) => Err(usage()),
        None => Ok(path.display().to_string()),
    }
}

pub fn parse_list(args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter();
    let mut json_out = false;
    let mut socket = None;
    let mut words = Vec::new();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => json_out = true,
            "--socket" => socket = Some(PathBuf::from(rest.next().ok_or_else(usage)?)),
            flag if flag.starts_with("--") => return Err(usage()),
            _ => words.push(arg.clone()),
        }
    }
    Ok(Args {
        body: json!({"path": folder(words.iter(), cwd)?}),
        json: json_out,
        socket,
    })
}

pub fn parse_set(args: &[String], cwd: &Path) -> Result<(Value, Scanned), String> {
    let scanned = scan_with_flags(args, USAGE, &[], &[])?;
    let mut words = scanned.words.iter();
    let on = match words.next().map(String::as_str) {
        Some("on") => true,
        Some("off") => false,
        _ => return Err(usage()),
    };
    let lesson = words.next().ok_or_else(usage)?.clone();
    let path = folder(words, cwd)?;
    if !on && scanned.flags.reason.is_none() {
        return Err(usage());
    }
    let mut body =
        json!({"path": path, "lesson": lesson, "on": on, "consent": consent_of(&scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

pub fn done_text(lesson: &str, on: bool) -> String {
    match on {
        true => t::settings::checks_lessons_done_on(lesson),
        false => t::settings::checks_lessons_done_off(lesson),
    }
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
    let unread = lesson["unread"].as_str();
    let kept = lesson["keptBranch"].as_str();
    let more = [
        at_work.map(str::to_string),
        off.map(|why| match lesson["byAgent"] == json!(true) {
            true => t::settings::checks_lessons_by_agent(why),
            false => t::settings::checks_lessons_off_because(why),
        }),
        was.map(|why| match lesson["was"]["byAgent"] == json!(true) {
            true => t::settings::checks_lessons_was_off_by_agent(why),
            false => t::settings::checks_lessons_was_off(why),
        }),
        unread.map(t::settings::checks_lessons_elsewhere),
        kept.map(t::settings::checks_lessons_kept),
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
    if let Some(id) = reply["id"].as_str() {
        return t::settings::checks_lessons_not_off(id);
    }
    let mut lessons: Vec<&Value> = reply["lessons"].as_array().into_iter().flatten().collect();
    lessons.sort_by_key(|lesson| state_of(lesson).0);
    let unread = reply["unread"].as_str();
    let mut lines: Vec<String> = unread
        .map(t::settings::checks_lessons_unread)
        .into_iter()
        .collect();
    if reply["filesCut"] == json!(true) {
        lines.push(t::settings::checks_cut().to_string());
    }
    lines.extend(lessons.into_iter().map(line));
    if lines.is_empty() {
        return t::settings::checks_lessons_none().to_string();
    }
    lines.join("\n")
}

fn set(args: &[String], cwd: &Path) -> i32 {
    let (body, scanned) = match parse_set(args, cwd) {
        Ok(parsed) => parsed,
        Err(said) => return Failure::usage(said).report(contract::wants_json(args)),
    };
    let on = body["on"] == json!(true);
    let lesson = body["lesson"].as_str().unwrap_or_default().to_string();
    let op = ops::CHECKS_LESSONS_REQUEST_SET;
    through_card(op, body, &scanned, USAGE, move |reply, free| match free {
        true => text_for(reply),
        false => done_text(&lesson, on),
    })
}

pub fn run(list: bool, args: &[String]) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_default();
    if !list {
        return set(args, &cwd);
    }
    let json_out = contract::wants_json(args);
    let parsed = match parse_list(args, &cwd) {
        Ok(parsed) => parsed,
        Err(said) => return Failure::usage(said).report(json_out),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(client) => client,
        Err(failure) => return failure.report(json_out),
    };
    match contract::call(&mut client, ops::CHECKS_LESSONS_LIST, parsed.body) {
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
