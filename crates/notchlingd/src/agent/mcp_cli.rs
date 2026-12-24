use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card, Scanned};
use notchling_agent::mcp::mask;
use notchling_local_api::ops;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::time::Duration;

pub const USAGE: &str = "Usage: notchling agent mcp request set <name> [--replace] [--allow-http] [--env <KEY>=${vault:<entry>}]... [card options] -- <command> [args]\n       notchling agent mcp request set <name> --url <url> [--replace] [--allow-http] [--header <Name>=${vault:<entry>}]... [--headers-helper <command>] [card options]\n       notchling agent mcp request remove <name> [card options]\n       notchling agent mcp servers [--json] [--socket <path>]\n  card options: [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n  A secret is never a value: save it in the Vault and write ${vault:<entry>}.";
const CALL_WAIT: Duration = Duration::from_secs(15);

fn pairs(scanned: &Scanned, flag: &str) -> Result<Map<String, Value>, String> {
    let mut map = Map::new();
    for text in scanned.all(flag) {
        let (key, value) = text
            .split_once('=')
            .ok_or_else(|| format!("--{flag} needs NAME=VALUE.\n{USAGE}"))?;
        map.insert(key.to_string(), json!(value));
    }
    Ok(map)
}

pub fn server_body(scanned: &Scanned, command: &[String]) -> Result<Value, String> {
    let env = pairs(scanned, "env")?;
    let headers = pairs(scanned, "header")?;
    let helper = scanned.one("headers-helper");
    let mut server = Map::new();
    match (scanned.one("url"), command.split_first()) {
        (Some(_), Some(_)) => return Err(format!("Give a command or --url, not both.\n{USAGE}")),
        (Some(url), None) => {
            if !env.is_empty() {
                return Err(format!(
                    "--env is for command servers; use --header.\n{USAGE}"
                ));
            }
            server.insert("type".into(), json!("http"));
            server.insert("url".into(), json!(url));
            if !headers.is_empty() {
                server.insert("headers".into(), Value::Object(headers));
            }
            if let Some(helper) = helper {
                server.insert("headersHelper".into(), json!(helper));
            }
        }
        (None, Some((program, args))) => {
            if !headers.is_empty() {
                return Err(format!(
                    "--header is for --url servers; use --env.\n{USAGE}"
                ));
            }
            if helper.is_some() {
                return Err(format!("--headers-helper is for --url servers.\n{USAGE}"));
            }
            server.insert("command".into(), json!(program));
            if !args.is_empty() {
                server.insert("args".into(), json!(args));
            }
            if !env.is_empty() {
                server.insert("env".into(), Value::Object(env));
            }
        }
        (None, None) => return Err(format!("Give -- <command> [args] or --url.\n{USAGE}")),
    }
    if scanned.one("allow-http").is_some() {
        server.insert("allowHttp".into(), json!(true));
    }
    Ok(Value::Object(server))
}

pub fn request_body(action: &str, scanned: &Scanned, command: &[String]) -> Result<Value, String> {
    let name = match scanned.words.as_slice() {
        [name] => name.as_str(),
        _ => return Err(USAGE.to_string()),
    };
    let mut body = json!({"action": action, "name": name, "consent": consent_of(scanned)});
    if action == "set" {
        body["server"] = server_body(scanned, command)?;
        if scanned.one("replace").is_some() {
            body["replace"] = json!(true);
        }
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok(body)
}

pub fn row_line(row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("-");
    let secrets: Vec<&str> = row["secrets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let vault = if secrets.is_empty() {
        String::new()
    } else {
        format!("  Vault: {}", secrets.join(", "))
    };
    format!(
        "{}  {}  {}{}",
        text("name"),
        text("kind"),
        text("summary"),
        vault
    )
}

pub(crate) fn quiet_scan(message: String) -> String {
    let flag = message
        .strip_prefix("Unknown option ")
        .and_then(|rest| rest.strip_suffix(&format!(".\n{USAGE}")));
    let Some(flag) = flag else {
        return message;
    };
    let shown = match flag.split_once('=') {
        Some((name, _)) => format!("{}={}", mask::text(name), mask::HIDDEN),
        None => mask::text(flag),
    };
    format!("Unknown option {shown}.\n{USAGE}")
}

pub(crate) fn scan(args: &[String], own: &[&str], flags: &[&str]) -> Result<Scanned, String> {
    scan_with_flags(args, USAGE, own, flags).map_err(quiet_scan)
}

pub(crate) fn split_command(args: &[String]) -> (&[String], Vec<String>) {
    match args.iter().position(|a| a == "--") {
        Some(at) => (&args[..at], args[at + 1..].to_vec()),
        None => (args, Vec::new()),
    }
}

fn card(action: &'static str, args: &[String]) -> i32 {
    let (head, command) = split_command(args);
    let json = contract::wants_json(head);
    let own: &[&str] = if action == "set" {
        &["--url", "--env", "--header", "--headers-helper"]
    } else {
        &[]
    };
    let scanned = match scan(head, own, &["--replace", "--allow-http"]) {
        Ok(s) => s,
        Err(m) => return Failure::usage(m).report(json),
    };
    let body = match request_body(action, &scanned, &command) {
        Ok(body) => body,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(ops::AGENT_MCP_REQUEST, body, &scanned, USAGE, |reply, _| {
        let name = reply
            .pointer("/result/name")
            .and_then(Value::as_str)
            .unwrap_or("the MCP server");
        match action {
            "set" => format!("Done: MCP server {name} is saved (the user said yes)."),
            _ => format!("Done: MCP server {name} is removed (the user said yes)."),
        }
    })
}

fn servers(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let scanned = match scan(args, &[], &[]) {
        Ok(s) if s.words.is_empty() => s,
        Ok(_) => return Failure::usage(USAGE.to_string()).report(json),
        Err(m) => return Failure::usage(m).report(json),
    };
    let mut client = match contract::connect(scanned.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, ops::AGENT_MCP_LIST, json!({})) {
        Ok(reply) if json => {
            println!("{}", contract::pretty(&reply));
            contract::OK
        }
        Ok(reply) => {
            let rows = reply["servers"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!(
                    "No MCP servers yet: notchling agent mcp request set <name> -- <command>."
                );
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

pub fn help() -> String {
    format!("{}\n{USAGE}", notchling_agent::mcp::commands::USAGE)
}

pub fn run(args: &[String]) -> i32 {
    run_to(args, &mut std::io::stdout())
}

pub(crate) fn run_to(args: &[String], out: &mut dyn Write) -> i32 {
    let json = contract::wants_json(split_command(args).0);
    if asks_for_help(args) {
        let _ = writeln!(out, "{}", help());
        return contract::OK;
    }
    match args.split_first() {
        Some((verb, [action, rest @ ..])) if verb == "request" => match action.as_str() {
            "set" => card("set", rest),
            "remove" => card("remove", rest),
            _ => Failure::usage(USAGE.to_string()).report(json),
        },
        Some((verb, rest)) if verb == "servers" => servers(rest),
        _ => Failure::usage(USAGE.to_string()).report(json),
    }
}

#[cfg(test)]
#[path = "mcp_cli_tests.rs"]
mod tests;
