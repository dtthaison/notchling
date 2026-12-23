use crate::contract::{self, Failure};
use crate::disk::{self, clean};
use crate::jobs_cli::{consent_of, scan, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

const USAGE: &str = "Usage: notchling disk status [--json] [--socket <path>]\n       notchling disk clean [--dry-run] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--json] [--socket <path>]\n       clean lists the build folders Notchling made for editing jobs and, after a card, deletes the ones whose worktree is gone or whose branch is merged";

enum Plan {
    Status(Option<PathBuf>),
    Clean(Scanned),
}

fn parse(args: &[String]) -> Result<Plan, String> {
    match args.first().map(String::as_str) {
        Some("status") => {
            let scanned = scan(&args[1..], USAGE, &[])?;
            if !scanned.words.is_empty() || scanned.flags.dry_run {
                return Err(USAGE.into());
            }
            Ok(Plan::Status(scanned.socket))
        }
        Some("clean") => {
            let scanned = scan(&args[1..], USAGE, &[])?;
            if !scanned.words.is_empty() {
                return Err(USAGE.into());
            }
            Ok(Plan::Clean(scanned))
        }
        _ => Err(USAGE.into()),
    }
}

fn status(socket: Option<&std::path::Path>, json: bool) -> i32 {
    let reply = contract::connect(socket)
        .and_then(|mut client| contract::call(&mut client, ops::DISK_STATUS, json!({})));
    let status = match reply {
        Ok(status) => status,
        Err(failure) => return failure.with_op(ops::DISK_STATUS).report(json),
    };
    let mut out = std::io::stdout().lock();
    if json {
        let _ = writeln!(out, "{status}");
    } else {
        for line in disk::status_lines(&status) {
            let _ = writeln!(out, "{line}");
        }
    }
    contract::OK
}

fn body_of(scanned: &Scanned) -> Value {
    let mut body = json!({"consent": consent_of(scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    body
}

fn dry_run(scanned: &Scanned) -> i32 {
    let json = scanned.json;
    let reply = contract::connect(scanned.socket.as_deref())
        .and_then(|mut client| contract::call(&mut client, ops::DISK_CLEAN, body_of(scanned)));
    let reply = match reply {
        Ok(reply) => reply,
        Err(failure) => return failure.with_op(ops::DISK_CLEAN).report(json),
    };
    let mut out = std::io::stdout().lock();
    if json {
        let _ = writeln!(out, "{}", contract::pretty(&reply));
    } else {
        for line in clean::lines_of(&reply) {
            let _ = writeln!(out, "{line}");
        }
    }
    contract::OK
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    match parse(args) {
        Err(why) => Failure::usage(format!("notchling: {why}")).report(json),
        Ok(Plan::Status(socket)) => status(socket.as_deref(), json),
        Ok(Plan::Clean(scanned)) if scanned.flags.dry_run => dry_run(&scanned),
        Ok(Plan::Clean(scanned)) => through_card(
            ops::DISK_CLEAN,
            body_of(&scanned),
            &scanned,
            USAGE,
            |reply, free| {
                if free {
                    clean::lines_of(reply).join("\n")
                } else {
                    clean::done_line(reply)
                }
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn status_takes_json_and_a_socket() {
        assert!(matches!(
            parse(&args(&["status", "--json"])),
            Ok(Plan::Status(None))
        ));
        match parse(&args(&["status", "--socket", "/tmp/s"])) {
            Ok(Plan::Status(Some(path))) => assert_eq!(path, PathBuf::from("/tmp/s")),
            _ => panic!("status with a socket"),
        }
    }

    #[test]
    fn clean_takes_dry_run_json_and_the_card_flags() {
        match parse(&args(&[
            "clean",
            "--dry-run",
            "--json",
            "--reason",
            "free space",
            "--no-wait",
        ])) {
            Ok(Plan::Clean(scanned)) => {
                assert!(scanned.flags.dry_run && scanned.json && !scanned.flags.wait);
                let body = body_of(&scanned);
                assert_eq!(body["dryRun"], true);
                assert_eq!(body["consent"]["reason"], "free space");
            }
            _ => panic!("clean"),
        }
        match parse(&args(&["clean"])) {
            Ok(Plan::Clean(scanned)) => assert!(body_of(&scanned).get("dryRun").is_none()),
            _ => panic!("clean"),
        }
    }

    #[test]
    fn anything_else_is_a_usage_error() {
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["wipe"])).is_err());
        assert!(parse(&args(&["status", "--all"])).is_err());
        assert!(parse(&args(&["status", "--socket"])).is_err());
        assert!(parse(&args(&["status", "--dry-run"])).is_err());
        assert!(parse(&args(&["clean", "extra"])).is_err());
        assert!(parse(&args(&["clean", "--everything"])).is_err());
    }
}
