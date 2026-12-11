use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::path::Path;

pub const USAGE: &str = "Usage: notchling file edit-request <path> --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       edit-request puts a card in front of the user that opens the file in Chat's editor; the reply says only whether it was saved or cancelled, never the file's text";

pub fn body(args: &[String], cwd: &Path) -> Result<(Value, Scanned), String> {
    if args.first().map(String::as_str) != Some("edit-request") {
        return Err(USAGE.to_string());
    }
    let scanned = scan_with_flags(&args[1..], USAGE, &[], &[])?;
    let path = match scanned.words.as_slice() {
        [word] if Path::new(word).is_absolute() => Path::new(word).to_path_buf(),
        [word] => cwd.join(word),
        _ => return Err(USAGE.to_string()),
    };
    if scanned
        .flags
        .reason
        .as_deref()
        .is_none_or(|r| r.trim().is_empty())
    {
        return Err(USAGE.to_string());
    }
    let mut body = json!({"path": path.display().to_string(), "consent": consent_of(&scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match body(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(ops::FILE_EDIT_REQUEST, body, &scanned, USAGE, |reply, _| {
        crate::file_asks::said(reply).to_string()
    })
}

#[cfg(test)]
#[path = "file_cli_tests.rs"]
mod file_cli_tests;
