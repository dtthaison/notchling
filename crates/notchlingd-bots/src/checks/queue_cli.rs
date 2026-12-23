use crate::contract::{self, Failure};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: notchling checks queue [--json] [--socket <path>]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub json: bool,
    pub socket: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        json: false,
        socket: None,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => parsed.json = true,
            "--socket" => {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                parsed.socket = Some(PathBuf::from(value));
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(parsed)
}

fn seconds(ms: &Value) -> String {
    (ms.as_u64().unwrap_or(0) / 1000).to_string()
}

pub fn text_for(reply: &Value) -> String {
    let running = reply["running"].as_array().cloned().unwrap_or_default();
    let waiting = reply["waiting"].as_array().cloned().unwrap_or_default();
    let mut lines = vec![t::inbox::checks_queue_limit(&reply["limit"].to_string())];
    if running.is_empty() && waiting.is_empty() {
        lines.push(t::inbox::checks_queue_empty().to_string());
    }
    for row in &running {
        lines.push(t::inbox::checks_queue_running(
            row["name"].as_str().unwrap_or("?"),
            &seconds(&row["ranMs"]),
        ));
    }
    for row in &waiting {
        lines.push(t::inbox::checks_queue_waiting(
            &row["position"].to_string(),
            row["name"].as_str().unwrap_or("?"),
            row["waitingFor"].as_str().unwrap_or("?"),
            &seconds(&row["waitedMs"]),
        ));
    }
    lines.join("\n")
}

pub fn run(args: &[String]) -> i32 {
    let json_out = contract::wants_json(args);
    let parsed = match parse(args) {
        Ok(p) => p,
        Err(m) => return Failure::usage(m).report(json_out),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json_out),
    };
    match contract::call(&mut client, ops::CHECKS_QUEUE, json!({})) {
        Ok(reply) => {
            let shown = if parsed.json {
                contract::pretty(&reply)
            } else {
                text_for(&reply)
            };
            let _ = writeln!(std::io::stdout(), "{shown}");
            contract::OK
        }
        Err(failure) => failure.report(json_out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn takes_only_json_and_a_socket() {
        let parsed = parse(&words(&["--json", "--socket", "/tmp/s"])).unwrap();
        assert!(parsed.json);
        assert_eq!(parsed.socket, Some(PathBuf::from("/tmp/s")));
        assert!(parse(&words(&["/some/path"])).is_err());
        assert!(parse(&words(&["--socket"])).is_err());
    }

    #[test]
    fn the_text_lists_running_then_waiting_runs() {
        let reply = json!({
            "limit": 1,
            "running": [{"project": "/a", "name": "a", "ranMs": 12_000}],
            "waiting": [
                {"project": "/b", "name": "b", "position": 1, "waitingFor": "a", "waitedMs": 5_000},
                {"project": "/c", "name": "c", "position": 2, "waitingFor": "b", "waitedMs": 1_000}
            ],
        });
        let text = text_for(&reply);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(lines[0].contains('1'), "{text}");
        assert!(lines[1].contains('a') && lines[1].contains("12"), "{text}");
        assert!(lines[2].starts_with("1."), "{text}");
        assert!(
            lines[2].contains("waiting") && lines[2].contains("for"),
            "{text}"
        );
        assert!(
            lines[3].starts_with("2.") && lines[3].contains('b'),
            "{text}"
        );
    }

    #[test]
    fn an_empty_queue_says_so() {
        let text = text_for(&json!({"limit": 2, "running": [], "waiting": []}));
        assert!(text.lines().count() == 2, "{text}");
    }
}
