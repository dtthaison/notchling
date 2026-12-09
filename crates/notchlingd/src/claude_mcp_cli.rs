use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::time::Duration;

pub const USAGE: &str = "Usage: notchling mcp list [<name>] [--project <dir>] [--json] [--socket <path>]\n       notchling mcp add <name> --url <url> [--kind http|sse] [--header <Name>=${vault:<entry>}]... [--scope local|user|project] [--project <dir>] [card options]\n       notchling mcp add <name> [--env <KEY>=${vault:<entry>}]... [--scope local|user|project] [--project <dir>] [card options] -- <command> [args]\n       notchling mcp add --preset <notion|linear|sentry|atlassian|asana> [<name>] [--scope ...] [--project <dir>] [card options]\n       notchling mcp remove <name> [--scope local|user|project] [--project <dir>] [card options]\n       notchling mcp login <name> [--project <dir>] [card options]\n  card options: [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n  Adds Claude Code MCP servers for this project. A secret is never a value: save it in the Vault and write ${vault:<entry>}. The user says yes on a card; a running session picks the server up after it restarts.";
const CALL_WAIT: Duration = Duration::from_secs(120);

fn pair(text: &str, flag: &str) -> Result<Value, String> {
    let (key, value) = text
        .split_once('=')
        .ok_or_else(|| format!("--{flag} needs NAME=VALUE.\n{USAGE}"))?;
    let vault = value
        .strip_prefix("${vault:")
        .and_then(|rest| rest.strip_suffix('}'));
    Ok(match vault {
        Some(entry) => json!({"key": key, "vault": entry}),
        None => json!({"key": key, "value": value}),
    })
}

fn pairs(scanned: &Scanned, flag: &str) -> Result<Vec<Value>, String> {
    scanned.all(flag).iter().map(|t| pair(t, flag)).collect()
}

pub fn split_command(args: &[String]) -> (&[String], Vec<String>) {
    match args.iter().position(|a| a == "--") {
        Some(at) => (&args[..at], args[at + 1..].to_vec()),
        None => (args, Vec::new()),
    }
}

pub fn scan(args: &[String], own: &[&str]) -> Result<Scanned, String> {
    scan_with_flags(args, USAGE, own, &[])
}

fn spec_body(scanned: &Scanned, command: &[String]) -> Result<Value, String> {
    let name = scanned.words.first().cloned().unwrap_or_default();
    let env = pairs(scanned, "env")?;
    let headers = pairs(scanned, "header")?;
    let mut spec = serde_json::Map::new();
    spec.insert("name".into(), json!(name));
    match (scanned.one("url"), command.split_first()) {
        (Some(_), Some(_)) => return Err(format!("Give a command or --url, not both.\n{USAGE}")),
        (Some(url), None) => {
            if !env.is_empty() {
                return Err(format!(
                    "--env is for command servers; use --header.\n{USAGE}"
                ));
            }
            let kind = scanned.one("kind").unwrap_or("http");
            spec.insert("kind".into(), json!(kind));
            spec.insert("url".into(), json!(url));
            spec.insert("headers".into(), json!(headers));
        }
        (None, Some((program, args))) => {
            if !headers.is_empty() {
                return Err(format!(
                    "--header is for --url servers; use --env.\n{USAGE}"
                ));
            }
            spec.insert("kind".into(), json!("stdio"));
            spec.insert("command".into(), json!(program));
            spec.insert("args".into(), json!(args));
            spec.insert("env".into(), json!(env));
        }
        (None, None) => {
            return Err(format!(
                "Give -- <command> [args], --url or --preset.\n{USAGE}"
            ))
        }
    }
    Ok(Value::Object(spec))
}

pub fn request_body(action: &str, scanned: &Scanned, command: &[String]) -> Result<Value, String> {
    let mut body = json!({"action": action, "consent": consent_of(scanned)});
    if let Some(project) = scanned.one("project") {
        body["project"] = json!(project);
    }
    if let Some(scope) = scanned.one("scope") {
        body["scope"] = json!(scope);
    }
    match action {
        "add" => match scanned.one("preset") {
            Some(preset) => body["preset"] = json!(preset),
            None => {
                if scanned.words.len() != 1 {
                    return Err(USAGE.to_string());
                }
                body["spec"] = spec_body(scanned, command)?;
            }
        },
        _ => match scanned.words.as_slice() {
            [name] => body["name"] = json!(name),
            _ => return Err(USAGE.to_string()),
        },
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(body)
}

pub fn row_line(row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("-");
    let reason = match row.get("reason").and_then(Value::as_str) {
        Some(r) if !r.is_empty() => format!("  ({r})"),
        _ => String::new(),
    };
    format!(
        "{}  {}  {}  {}  {}{}",
        text("name"),
        text("scope"),
        text("kind"),
        text("summary"),
        text("state"),
        reason
    )
}

fn card(action: &'static str, args: &[String]) -> i32 {
    let (head, command) = split_command(args);
    let json = contract::wants_json(head);
    let own: &[&str] = match action {
        "add" => &[
            "--url",
            "--kind",
            "--env",
            "--header",
            "--scope",
            "--project",
            "--preset",
        ],
        "remove" => &["--scope", "--project"],
        _ => &["--project"],
    };
    let scanned = match scan(head, own) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let body = match request_body(action, &scanned, &command) {
        Ok(body) => body,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(
        ops::CLAUDE_MCP_REQUEST,
        body,
        &scanned,
        USAGE,
        move |reply, _| {
            let name = reply
                .pointer("/request/target")
                .or_else(|| reply.pointer("/result/name"))
                .and_then(Value::as_str)
                .unwrap_or("the MCP server");
            match action {
                "add" => format!(
                    "Done: MCP server {name} is added (the user said yes). A running session picks it up after it restarts."
                ),
                "remove" => format!("Done: MCP server {name} is removed (the user said yes)."),
                _ => format!("Done: sign-in for {name} started (the user said yes)."),
            }
        },
    )
}

fn list(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, &["--project"]) {
        Ok(s) if s.words.len() <= 1 => s,
        Ok(_) => return Failure::usage(USAGE.to_string()).report(json),
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    let mut body = json!({});
    if let Some(project) = scanned.one("project") {
        body["project"] = json!(project);
    }
    if let Some(name) = scanned.words.first() {
        body["name"] = json!(name);
    }
    match contract::call(&mut client, ops::CLAUDE_MCP_LIST, body) {
        Ok(reply) if json => {
            println!("{}", contract::pretty(&reply));
            contract::OK
        }
        Ok(reply) => {
            if let Some(server) = reply.get("server") {
                println!("{}", row_line(server));
                return contract::OK;
            }
            let rows = reply["servers"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!("No MCP servers yet: notchling mcp add <name> --url <url>.");
            }
            for row in &rows {
                println!("{}", row_line(row));
            }
            contract::OK
        }
        Err(failure) => failure.report(json),
    }
}

pub(crate) fn asks_for_help(args: &[String]) -> bool {
    let head: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .take_while(|a| *a != "--")
        .collect();
    head.first() == Some(&"help") || head.iter().any(|a| matches!(*a, "--help" | "-h"))
}

pub fn run(args: &[String]) -> i32 {
    run_to(args, &mut std::io::stdout())
}

pub(crate) fn run_to(args: &[String], out: &mut dyn Write) -> i32 {
    let json = contract::wants_json(split_command(args).0);
    if asks_for_help(args) {
        let _ = writeln!(out, "{USAGE}");
        return contract::OK;
    }
    match args.split_first() {
        Some((verb, rest)) if verb == "list" => list(rest),
        Some((verb, rest)) if verb == "add" => card("add", rest),
        Some((verb, rest)) if verb == "remove" => card("remove", rest),
        Some((verb, rest)) if verb == "login" => card("login", rest),
        _ => Failure::usage(USAGE.to_string()).report(json),
    }
}

#[cfg(test)]
#[path = "claude_mcp_cli_tests.rs"]
mod tests;
