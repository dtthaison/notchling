use crate::commands::{read, row, Row, READ_EXITS};
use crate::contract::{self, Failure};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str =
    "Usage: notchling checks scan|scorecard [<path>] [--json] [--socket <path>]";

pub const ROWS: &[Row] = &[
    row(
        "checks scan",
        "notchling checks scan [<path>] [--json] [--socket <path>]",
        "read a project's files and show which of the seven check layers it has, with the file and line behind each, without running anything; keeps the scorecard",
        &[read("checks.scan")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "checks scorecard",
        "notchling checks scorecard [<path>] [--json] [--socket <path>]",
        "the last scorecard kept for a project (scanned now if there is none), or every kept scorecard when no path is given",
        &[read("checks.scorecard")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub op: &'static str,
    pub path: Option<PathBuf>,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

pub fn parse(args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter();
    let op = match rest.next().map(String::as_str) {
        Some("scan") => ops::CHECKS_SCAN,
        Some("scorecard") => ops::CHECKS_SCORECARD,
        _ => return Err(USAGE.to_string()),
    };
    let mut parsed = Args {
        op,
        path: None,
        json: false,
        socket: None,
    };
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--socket" => {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                parsed.socket = Some(PathBuf::from(value));
            }
            flag if flag.starts_with("--") => return Err(USAGE.to_string()),
            word if parsed.path.is_none() => {
                let path = Path::new(word);
                parsed.path = Some(if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    cwd.join(path)
                });
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    if parsed.op == ops::CHECKS_SCAN && parsed.path.is_none() {
        parsed.path = Some(cwd.to_path_buf());
    }
    Ok(parsed)
}

pub fn body(args: &Args) -> Value {
    match &args.path {
        Some(path) => json!({"path": path.display().to_string()}),
        None => json!({}),
    }
}

fn mark(state: &str) -> &'static str {
    match state {
        "present" => "yes ",
        "partial" => "some",
        "missing" => "no  ",
        _ => "n.a.",
    }
}

fn card_text(card: &Value, out: &mut String) {
    let project = card["project"].as_str().unwrap_or("?");
    let stacks: Vec<&str> = card["stacks"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    out.push_str(&format!(
        "{project} ({})\n{} of {} layers good, {} partial\n",
        if stacks.is_empty() {
            "no stack found".to_string()
        } else {
            stacks.join(", ")
        },
        card["summary"]["good"],
        card["summary"]["of"],
        card["summary"]["partial"],
    ));
    for layer in card["layers"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "\n{}  {}\n",
            layer["id"].as_str().unwrap_or("?"),
            layer["state"].as_str().unwrap_or("?")
        ));
        for item in layer["items"].as_array().into_iter().flatten() {
            let state = item["state"].as_str().unwrap_or("");
            let mut line = format!(
                "  {} {}{}",
                mark(state),
                item["item"].as_str().unwrap_or("?"),
                if item["core"] == json!(true) {
                    ""
                } else {
                    " (optional)"
                }
            );
            if let (Some(with), Some(of)) =
                (item["packagesWith"].as_u64(), item["packagesOf"].as_u64())
            {
                line.push_str(&format!("  {with} of {of} packages"));
            }
            if let Some(first) = item["evidence"].get(0) {
                line.push_str(&format!("  {}", first["file"].as_str().unwrap_or("")));
                if let Some(n) = first["line"].as_u64() {
                    line.push_str(&format!(":{n}"));
                }
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
}

pub fn text(reply: &Value) -> String {
    let mut out = String::new();
    let cards: Vec<&Value> = match reply.get("scorecard") {
        Some(card) => vec![card],
        None => reply["scorecards"]
            .as_array()
            .map(|a| a.iter().collect())
            .unwrap_or_default(),
    };
    if cards.is_empty() {
        return "No scorecards yet. Run: notchling checks scan <path>".to_string();
    }
    for (i, card) in cards.iter().enumerate() {
        if i > 0 {
            out.push_str("\n\n");
        }
        card_text(card, &mut out);
    }
    out.trim_end().to_string()
}

pub fn run(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = match parse(args, &cwd) {
        Ok(p) => p,
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    match contract::call(&mut client, parsed.op, body(&parsed)) {
        Ok(reply) => {
            let shown = if parsed.json {
                contract::pretty(&reply)
            } else {
                text(&reply)
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

#[cfg(test)]
#[path = "checks_cli_tests.rs"]
mod checks_cli_tests;
