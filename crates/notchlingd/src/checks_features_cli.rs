use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_engine::checks::features::MAX_BYTES;
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks features [<path>] [--json] [--socket <path>]\n       notchling checks features draft [<path>] [--json] [--socket <path>]\n       notchling checks features propose [<path>] [--file <features.json>] [--expect <sha256>|none] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       propose puts a card in front of the user to write .notchling/features.json (the draft unless --file names one); --expect is the SHA-256 checks features showed, or none when there was no file";

const PROPOSE_OWN: [&str; 2] = ["--file", "--expect"];

fn place(word: &str, cwd: &Path) -> PathBuf {
    let path = Path::new(word);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

fn project_of(scanned: &Scanned, cwd: &Path) -> Result<PathBuf, String> {
    match scanned.words.as_slice() {
        [] => Ok(cwd.to_path_buf()),
        [word] => Ok(place(word, cwd)),
        _ => Err(USAGE.to_string()),
    }
}

fn read_file(path: &Path) -> Result<Value, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!(
            "{} is over {} KiB",
            path.display(),
            MAX_BYTES / 1024
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{} is not JSON: {e}", path.display()))
}

pub fn read_body(args: &[String], cwd: &Path) -> Result<(Value, Scanned), String> {
    let scanned = scan_with_flags(args, USAGE, &[], &[])?;
    let root = project_of(&scanned, cwd)?;
    Ok((json!({"path": root.display().to_string()}), scanned))
}

pub fn propose_body(args: &[String], cwd: &Path) -> Result<(Value, Scanned), String> {
    let scanned = scan_with_flags(args, USAGE, &PROPOSE_OWN, &[])?;
    let root = project_of(&scanned, cwd)?;
    let mut body = json!({"path": root.display().to_string(), "consent": consent_of(&scanned)});
    if let Some(file) = scanned.one("file") {
        body["content"] = read_file(&place(file, cwd))?;
    }
    match scanned.one("expect") {
        None => {}
        Some("none") => body["expectSha256"] = Value::Null,
        Some(sha) => body["expectSha256"] = json!(sha),
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

fn feature_lines(content: &Value, out: &mut String) {
    for f in content["features"].as_array().into_iter().flatten() {
        let surfaces: Vec<&str> = f["surfaces"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        out.push_str(&format!(
            "\n{}  {}{}\n",
            f["id"].as_str().unwrap_or("?"),
            f["title"].as_str().unwrap_or(""),
            if surfaces.is_empty() {
                String::new()
            } else {
                format!("  [{}]", surfaces.join(", "))
            }
        ));
        for e in f["entryPoints"].as_array().into_iter().flatten() {
            out.push_str(&format!("  > {}\n", e.as_str().unwrap_or("")));
        }
        for j in f["journeys"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  - {}  {}\n",
                j["id"].as_str().unwrap_or("?"),
                j["title"].as_str().unwrap_or("")
            ));
        }
    }
}

pub fn text_for(op: &str, reply: &Value) -> String {
    let mut out = String::new();
    if op == ops::CHECKS_FEATURES_DRAFT {
        out.push_str(&format!(
            "draft for {}  {} features, {} journeys\n",
            reply["project"].as_str().unwrap_or("?"),
            reply["features"],
            reply["journeys"]
        ));
        let sources: Vec<&str> = reply["sources"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !sources.is_empty() {
            out.push_str(&format!("from {}\n", sources.join(", ")));
        }
        feature_lines(&reply["draft"], &mut out);
        out.push_str(&format!(
            "\nwrite it: notchling checks features propose {} --reason <text>\n",
            reply["project"].as_str().unwrap_or(".")
        ));
        return out.trim_end().to_string();
    }
    out.push_str(&format!(
        "{}  {}\n",
        reply["project"].as_str().unwrap_or("?"),
        reply["file"].as_str().unwrap_or("")
    ));
    if reply["found"] != json!(true) {
        out.push_str("no features.json yet; see a draft with: notchling checks features draft\n");
        return out.trim_end().to_string();
    }
    if let Some(sha) = reply["sha256"].as_str() {
        out.push_str(&format!("sha256 {sha}\n"));
    }
    if let Some(error) = reply["error"].as_str() {
        out.push_str(&format!("not valid: {error}\n"));
        return out.trim_end().to_string();
    }
    out.push_str(&format!(
        "{} features, {} journeys\n",
        reply["features"], reply["journeys"]
    ));
    feature_lines(&reply["content"], &mut out);
    out.trim_end().to_string()
}

fn read(args: &[String], op: &'static str) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match read_body(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    match contract::call(&mut client, op, body) {
        Ok(reply) => {
            let shown = if scanned.json {
                contract::pretty(&reply)
            } else {
                text_for(op, &reply)
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

fn propose(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match propose_body(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(
        ops::CHECKS_FEATURES_REQUEST_SET,
        body,
        &scanned,
        USAGE,
        |reply, _| {
            let features = reply
                .pointer("/result/features")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            format!("Done: features.json is written with {features} features (the user said yes).")
        },
    )
}

pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("draft") => read(&args[1..], ops::CHECKS_FEATURES_DRAFT),
        Some("propose") => propose(&args[1..]),
        _ => read(args, ops::CHECKS_FEATURES),
    }
}

#[cfg(test)]
#[path = "checks_features_cli_tests.rs"]
mod checks_features_cli_tests;
