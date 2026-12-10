use crate::commands::{acts, app, read, row, Row, ACT_EXITS, READ_EXITS};
use crate::contract::{self, Failure};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks scan|scorecard|config [<path>] [--json] [--socket <path>]\n       notchling checks run [<path>] [--set <name>] [--json] [--socket <path>]\n       notchling checks approve [<path>] --set <name> --hash <sha256> [--json] [--socket <path>]";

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
    row(
        "checks config",
        "notchling checks config [<path>] [--json] [--socket <path>]",
        "the project's check sets from .notchling/checks.json, each with its SHA-256, whether this Mac approved those exact bytes, and its last run",
        &[read("checks.config.get")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "checks run",
        "notchling checks run [<path>] [--set <name>] [--json] [--socket <path>]",
        "run a check set (fast when none is named) now, sandboxed with the network off unless the set allows it; only a set this Mac approved with its current hash runs",
        &[acts("checks.run")],
        "none",
        true,
        ACT_EXITS,
        "notchling",
    ),
    row(
        "checks approve",
        "notchling checks approve [<path>] --set <name> --hash <sha256> [--json] [--socket <path>]",
        "approve a check set's exact bytes on this Mac; the user's own command, an agent gets needs_approval",
        &[app("checks.config.approve")],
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
    pub set: Option<String>,
    pub hash: Option<String>,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

pub fn parse(args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter();
    let op = match rest.next().map(String::as_str) {
        Some("scan") => ops::CHECKS_SCAN,
        Some("scorecard") => ops::CHECKS_SCORECARD,
        Some("config") => ops::CHECKS_CONFIG_GET,
        Some("run") => ops::CHECKS_RUN,
        Some("approve") => ops::CHECKS_CONFIG_APPROVE,
        _ => return Err(USAGE.to_string()),
    };
    let mut parsed = Args {
        op,
        path: None,
        set: None,
        hash: None,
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
            "--set" if op != ops::CHECKS_SCAN && op != ops::CHECKS_SCORECARD => {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                parsed.set = Some(value.clone());
            }
            "--hash" if op == ops::CHECKS_CONFIG_APPROVE => {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                parsed.hash = Some(value.clone());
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
    if parsed.op != ops::CHECKS_SCORECARD && parsed.path.is_none() {
        parsed.path = Some(cwd.to_path_buf());
    }
    if parsed.op == ops::CHECKS_CONFIG_APPROVE && (parsed.set.is_none() || parsed.hash.is_none()) {
        return Err(USAGE.to_string());
    }
    Ok(parsed)
}

pub fn body(args: &Args) -> Value {
    let mut body = match &args.path {
        Some(path) => json!({"path": path.display().to_string()}),
        None => json!({}),
    };
    if let Some(set) = &args.set {
        body["set"] = json!(set);
    }
    if let Some(hash) = &args.hash {
        body["hash"] = json!(hash);
    }
    body
}

fn config_text(reply: &Value) -> String {
    let mut out = format!(
        "{}  {}\n",
        reply["project"].as_str().unwrap_or("?"),
        reply["file"].as_str().unwrap_or("")
    );
    if let Some(error) = reply["error"].as_str() {
        out.push_str(&format!("error: {error}\n"));
    }
    if reply["found"] == json!(false) {
        out.push_str("no check sets yet\n");
    }
    for set in reply["sets"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "\n{}  {}  {}\n",
            set["name"].as_str().unwrap_or("?"),
            set["state"].as_str().unwrap_or("?"),
            set["hash"].as_str().unwrap_or(""),
        ));
        if let Some(error) = set["error"].as_str() {
            out.push_str(&format!("  error: {error}\n"));
        }
        for step in set["steps"].as_array().into_iter().flatten() {
            let argv: Vec<&str> = step["run"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            out.push_str(&format!(
                "  {}  {}\n",
                step["id"].as_str().unwrap_or("?"),
                argv.join(" ")
            ));
        }
        if let Some(last) = set.get("lastRun") {
            out.push_str(&format!(
                "  last run {}  {}\n",
                last["verdict"].as_str().unwrap_or("?"),
                last["at"].as_str().unwrap_or("")
            ));
        }
    }
    out.trim_end().to_string()
}

fn run_text(reply: &Value) -> String {
    let result = &reply["run"]["result"];
    let mut out = format!(
        "{}  {}  {} ms{}\n",
        result["set"].as_str().unwrap_or("?"),
        result["verdict"].as_str().unwrap_or("?"),
        result["ms"],
        if result["sandboxed"] == json!(true) {
            ""
        } else {
            "  (not isolated)"
        }
    );
    for step in result["steps"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "  {}  {}  {} ms\n",
            step["id"].as_str().unwrap_or("?"),
            step["verdict"].as_str().unwrap_or("?"),
            step["ms"]
        ));
        let verdict = step["verdict"].as_str().unwrap_or("");
        if verdict != "pass" && verdict != "skipped" {
            let output = step["output"].as_str().unwrap_or("");
            let lines: Vec<&str> = output.lines().collect();
            for line in &lines[lines.len().saturating_sub(20)..] {
                out.push_str(&format!("    {line}\n"));
            }
        }
    }
    out.trim_end().to_string()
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

pub fn text_for(op: &str, reply: &Value) -> String {
    match op {
        ops::CHECKS_CONFIG_GET => config_text(reply),
        ops::CHECKS_RUN => run_text(reply),
        ops::CHECKS_CONFIG_APPROVE => format!(
            "Approved {} on this Mac.",
            reply["approved"]["set"].as_str().unwrap_or("?")
        ),
        _ => text(reply),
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
                text_for(parsed.op, &reply)
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            if parsed.op == ops::CHECKS_RUN && reply["run"]["result"]["verdict"] != json!("pass") {
                return 1;
            }
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

#[cfg(test)]
#[path = "checks_cli_tests.rs"]
mod checks_cli_tests;
