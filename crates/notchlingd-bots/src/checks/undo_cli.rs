use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks setup undo [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       one card asks the user to take back the newest setup of checks in a project: its check file, approvals, Gate on Stop, Stop hook, and its queued and running upgrade jobs; what changed since stays and is named, and so do branches with work and pull requests\n       --dry-run prints what goes back and what stays, asks nobody and needs no --reason";

pub fn body(args: &[String], cwd: &Path) -> Result<(Value, Scanned), String> {
    let scanned = scan_with_flags(args, USAGE, &[], &[])?;
    let given = scanned.flags.reason.as_deref();
    if !scanned.flags.dry_run && given.is_none_or(str::is_empty) {
        return Err(USAGE.to_string());
    }
    let path = match scanned.words.as_slice() {
        [] => cwd.to_path_buf(),
        [word] if Path::new(word).is_absolute() => PathBuf::from(word),
        [word] => cwd.join(word),
        _ => return Err(USAGE.to_string()),
    };
    let mut body = json!({"path": path.display().to_string()});
    if !scanned.flags.dry_run {
        body["consent"] = consent_of(&scanned);
    }
    Ok((body, scanned))
}

fn lines(reply: &Value, lists: [&str; 2]) -> String {
    let rows = lists.iter().filter_map(|key| reply[*key].as_array());
    let texts = rows.flatten().filter_map(|row| row["text"].as_str());
    texts.map(|text| format!("\n  {text}")).collect()
}

pub fn plan_text(reply: &Value) -> String {
    let project = reply["project"].as_str().unwrap_or_default();
    match reply["canUndo"].as_bool() {
        Some(true) => t::settings::checks_undo_plan(project) + &lines(reply, ["goesBack", "stays"]),
        _ => reply["message"].as_str().unwrap_or_default().to_string(),
    }
}

pub fn done_text(reply: &Value) -> String {
    let done = reply.get("result").unwrap_or(reply);
    let project = done["project"].as_str().unwrap_or_default();
    t::settings::checks_undo_done(project) + &lines(done, ["wentBack", "stays"])
}

fn plan(body: Value, scanned: &Scanned) -> Result<String, Failure> {
    let mut client = contract::connect(scanned.socket.as_deref())?;
    let reply = contract::call(&mut client, ops::CHECKS_SETUP_UNDO_PLAN, body)?;
    Ok(match scanned.json {
        true => contract::pretty(&reply),
        false => plan_text(&reply),
    })
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match body(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    if !scanned.flags.dry_run {
        let op = ops::CHECKS_SETUP_UNDO_REQUEST;
        return through_card(op, body, &scanned, USAGE, |reply, _| done_text(reply));
    }
    match plan(body, &scanned) {
        Ok(shown) => {
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

#[cfg(test)]
#[path = "undo_cli_tests.rs"]
mod undo_cli_tests;
