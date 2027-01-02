use crate::contract::{self, Failure};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks gate [status] [<path>] [--session <id>] [--json] [--socket <path>]\n       notchling checks gate on|off [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] [--json] [--socket <path>]\n       notchling checks gate pause|resume --session <id> [--json] [--socket <path>]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub op: &'static str,
    pub body: Value,
    pub json: bool,
    pub socket: Option<PathBuf>,
}

fn usage() -> String {
    USAGE.to_string()
}

pub fn parse(args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter().peekable();
    let verb = match rest.peek().map(|s| s.as_str()) {
        Some(v @ ("status" | "on" | "off" | "pause" | "resume")) => {
            rest.next();
            v
        }
        _ => "status",
    };
    let op = match verb {
        "on" | "off" => ops::CHECKS_GATE_SET,
        "pause" | "resume" => ops::CHECKS_GATE_PAUSE,
        _ => ops::CHECKS_GATE_STATUS,
    };
    let mut body = json!({});
    let mut json_out = false;
    let mut socket = None;
    let mut path: Option<PathBuf> = None;
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(usage);
        match arg.as_str() {
            "--json" => json_out = true,
            "--socket" => socket = Some(PathBuf::from(value()?)),
            "--session" if op != ops::CHECKS_GATE_SET => body["session"] = json!(value()?),
            "--retries" if op == ops::CHECKS_GATE_SET => {
                let n: u64 = value()?.parse().map_err(|_| usage())?;
                body["maxRetries"] = json!(n);
            }
            "--on-timeout" if op == ops::CHECKS_GATE_SET => body["onTimeout"] = json!(value()?),
            "--feedback" if op == ops::CHECKS_GATE_SET => {
                let pair = value()?;
                let (tool, state) = pair.split_once('=').ok_or_else(usage)?;
                let on = match state {
                    "on" => true,
                    "off" => false,
                    _ => return Err(usage()),
                };
                body["feedback"][tool] = json!(on);
            }
            "--warm" if op == ops::CHECKS_GATE_SET => {
                body["warmStart"] = json!(match value()?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err(usage()),
                });
            }
            flag if flag.starts_with("--") => return Err(usage()),
            word if path.is_none() && op != ops::CHECKS_GATE_PAUSE => {
                let p = Path::new(word);
                path = Some(if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    cwd.join(p)
                });
            }
            _ => return Err(usage()),
        }
    }
    match op {
        ops::CHECKS_GATE_SET => {
            body["on"] = json!(verb == "on");
            body["path"] = json!(path
                .unwrap_or_else(|| cwd.to_path_buf())
                .display()
                .to_string());
        }
        ops::CHECKS_GATE_PAUSE => {
            if body.get("session").is_none() {
                return Err(usage());
            }
            body["paused"] = json!(verb == "pause");
        }
        _ => {
            if let Some(path) = path {
                body["path"] = json!(path.display().to_string());
            }
        }
    }
    Ok(Args {
        op,
        body,
        json: json_out,
        socket,
    })
}

fn row_text(row: &Value) -> String {
    let mut text = format!(
        "{}  {}  retries {}  on timeout {}",
        row["project"].as_str().unwrap_or("?"),
        if row["on"] == json!(true) {
            "on"
        } else {
            "off"
        },
        row["maxRetries"],
        row["onTimeout"].as_str().unwrap_or("pass"),
    );
    let fed: Vec<&str> = row["feedback"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !fed.is_empty() {
        text.push_str("  ");
        text.push_str(&notchling_locale::inbox::checks_gate_feedback_tools(
            &fed.join(", "),
        ));
    }
    if row["warmStart"] == json!(true) {
        text.push_str("  ");
        text.push_str(notchling_locale::inbox::checks_gate_warm_on());
    }
    if let Some(note) = row["note"].as_str() {
        text.push_str("  ");
        text.push_str(note);
    }
    if let Some(name) = row["waitingFor"].as_str() {
        text.push_str("  ");
        text.push_str(&notchling_locale::inbox::checks_gate_queued(name));
    }
    if let Some(percent) = row["warm"]["hitRate"].as_u64() {
        text.push_str("  ");
        text.push_str(&notchling_locale::inbox::checks_gate_warm_rate(percent));
    }
    if let Some(tokens) = row["saved"]["tokens"]
        .as_u64()
        .filter(|_| row["saved"]["estimate"] == true)
    {
        text.push_str("  ");
        text.push_str(&notchling_locale::cost::report_saved_checks(tokens));
    }
    text
}

pub fn text_for(op: &str, reply: &Value) -> String {
    match op {
        ops::CHECKS_GATE_SET => row_text(&reply["project"]),
        ops::CHECKS_GATE_PAUSE => format!(
            "Gate {} for {}.",
            if reply["paused"] == json!(true) {
                "paused"
            } else {
                "resumed"
            },
            reply["session"].as_str().unwrap_or("?")
        ),
        _ => {
            let mut lines: Vec<String> = reply["projects"]
                .as_array()
                .into_iter()
                .flatten()
                .map(row_text)
                .collect();
            if lines.is_empty() {
                lines.push("Gate on Stop is off for every project.".to_string());
            }
            for last in reply["last"].as_array().into_iter().flatten() {
                lines.push(format!(
                    "  {}  {}  {}",
                    last["at"].as_str().unwrap_or(""),
                    last["verdict"].as_str().unwrap_or("?"),
                    last["reason"]
                        .as_str()
                        .or_else(|| {
                            (last["why"] == "queued")
                                .then(|| last["note"].as_str())
                                .flatten()
                        })
                        .or_else(|| last["why"].as_str())
                        .unwrap_or("")
                ));
            }
            lines.join("\n")
        }
    }
}

pub fn run(args: &[String]) -> i32 {
    let json_out = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = match parse(args, &cwd) {
        Ok(p) => p,
        Err(m) => return Failure::usage(m).report(json_out),
    };
    let mut client = match contract::connect(parsed.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json_out),
    };
    match contract::call(&mut client, parsed.op, parsed.body.clone()) {
        Ok(reply) => {
            let shown = if parsed.json {
                contract::pretty(&reply)
            } else {
                text_for(parsed.op, &reply)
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

    fn p(args: &[&str]) -> Result<Args, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse(&args, Path::new("/work"))
    }

    #[test]
    fn status_is_the_default() {
        let a = p(&[]).unwrap();
        assert_eq!(a.op, ops::CHECKS_GATE_STATUS);
        assert_eq!(a.body, json!({}));
        let a = p(&["status", "--session", "s1", "--json"]).unwrap();
        assert_eq!(a.body, json!({"session": "s1"}));
        assert!(a.json);
    }

    #[test]
    fn on_and_off_name_the_project() {
        let a = p(&["on", "--retries", "2", "--on-timeout", "block"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_GATE_SET);
        assert_eq!(
            a.body,
            json!({"on": true, "path": "/work", "maxRetries": 2, "onTimeout": "block"})
        );
        let a = p(&["off", "/elsewhere"]).unwrap();
        assert_eq!(a.body, json!({"on": false, "path": "/elsewhere"}));
    }

    #[test]
    fn feedback_is_set_per_tool() {
        let a = p(&[
            "on",
            "--feedback",
            "codex=on",
            "--feedback",
            "antigravity=off",
        ])
        .unwrap();
        assert_eq!(
            a.body,
            json!({"on": true, "path": "/work", "feedback": {"codex": true, "antigravity": false}})
        );
        assert!(p(&["on", "--feedback", "codex"]).is_err());
        assert!(p(&["on", "--feedback", "codex=yes"]).is_err());
        assert!(p(&["status", "--feedback", "codex=on"]).is_err());
    }

    #[test]
    fn status_labels_the_estimate_and_omits_it_without_history() {
        let plain = json!({"project": "/p", "on": true, "maxRetries": 3, "onTimeout": "pass", "feedback": []});
        assert_eq!(row_text(&plain), "/p  on  retries 3  on timeout pass");
        let both = json!({"project": "/p", "on": true, "maxRetries": 3, "onTimeout": "pass",
            "feedback": ["codex", "antigravity"], "saved": {"tokens": 120_400, "estimate": true}});
        let text = row_text(&both);
        assert!(
            text.contains(&notchling_locale::inbox::checks_gate_feedback_tools(
                "codex, antigravity"
            ))
        );
        assert!(text.contains("120") && text.contains("estimate"), "{text}");
    }

    #[test]
    fn warm_start_is_set_with_a_flag_and_shown_with_its_rate() {
        let a = p(&["on", "--warm", "on"]).unwrap();
        assert_eq!(
            a.body,
            json!({"on": true, "path": "/work", "warmStart": true})
        );
        let a = p(&["off", "--warm", "off"]).unwrap();
        assert_eq!(a.body["warmStart"], json!(false));
        assert!(p(&["on", "--warm", "yes"]).is_err());
        assert!(p(&["status", "--warm", "on"]).is_err());
        let row = json!({"project": "/p", "on": true, "maxRetries": 3, "onTimeout": "pass",
            "feedback": [], "warmStart": true, "warm": {"ready": 4, "hitRate": 80}});
        let text = row_text(&row);
        assert!(text.contains(notchling_locale::inbox::checks_gate_warm_on()));
        assert!(text.ends_with(&notchling_locale::inbox::checks_gate_warm_rate(80u64)));
        let early = json!({"project": "/p", "on": true, "maxRetries": 3, "onTimeout": "pass",
            "feedback": [], "warmStart": true, "warm": {"ready": 1}});
        assert!(row_text(&early).ends_with(notchling_locale::inbox::checks_gate_warm_on()));
    }

    #[test]
    fn pause_needs_a_session() {
        assert!(p(&["pause"]).is_err());
        let a = p(&["resume", "--session", "s1"]).unwrap();
        assert_eq!(a.body, json!({"session": "s1", "paused": false}));
        assert!(p(&["on", "--session", "s1"]).is_err());
    }
}
