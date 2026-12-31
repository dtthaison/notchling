use crate::contract::{self, Failure};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks mistakes [list] [<path>] [--fingerprint <fp>] [--source <source>] [--json] [--socket <path>]\n       notchling checks mistakes propose <fp> [<path>] [--json] [--socket <path>]\n       notchling checks mistakes record [<path>] --source gate|ci|review|guard [--session <id>] [--tool <t> --code <c>] [--test <name>] [--job <job> [--step <step>]] [--guard-rule <id>] [--category <c> [--rule <id>]] [--line <text>] [--file <f>] [--file-line <n>] [--run <id>] [--json] [--socket <path>]\n       notchling checks mistakes write <fp> [<path>] [--tool codex|agy|claude] [--json] [--socket <path>]\n       notchling checks mistakes not-now|never <fp> [<path>] [--json] [--socket <path>]\n       notchling checks mistakes ruled <fp> --rule <id> [<path>] [--json] [--socket <path>]";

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

fn flag_key(flag: &str) -> Option<&'static str> {
    match flag {
        "--source" => Some("source"),
        "--session" => Some("session"),
        "--tool" => Some("tool"),
        "--code" => Some("code"),
        "--test" => Some("test"),
        "--job" => Some("job"),
        "--step" => Some("step"),
        "--guard-rule" => Some("guardRule"),
        "--category" => Some("category"),
        "--rule" => Some("rule"),
        "--line" => Some("line"),
        "--file" => Some("file"),
        "--run" => Some("run"),
        _ => None,
    }
}

pub fn parse(args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter().peekable();
    let verb = match rest.peek().map(|s| s.as_str()) {
        Some(v @ ("list" | "propose" | "record" | "write" | "not-now" | "never" | "ruled")) => {
            rest.next();
            v
        }
        _ => "list",
    };
    let op = match verb {
        "propose" => ops::CHECKS_MISTAKES_PROPOSE,
        "record" => ops::CHECKS_MISTAKES_RECORD,
        "write" | "not-now" | "never" | "ruled" => ops::CHECKS_MISTAKES_ANSWER,
        _ => ops::CHECKS_MISTAKES_LIST,
    };
    let takes_print = matches!(verb, "propose" | "write" | "not-now" | "never" | "ruled");
    let mut body = json!({});
    let mut json_out = false;
    let mut socket = None;
    let mut path: Option<PathBuf> = None;
    let mut words: Vec<String> = Vec::new();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(usage);
        match arg.as_str() {
            "--json" => json_out = true,
            "--socket" => socket = Some(PathBuf::from(value()?)),
            "--fingerprint" if verb == "list" => body["fingerprint"] = json!(value()?),
            "--source" if verb == "list" => body["source"] = json!(value()?),
            "--file-line" if verb == "record" => {
                let n: u64 = value()?.parse().map_err(|_| usage())?;
                body["fileLine"] = json!(n);
            }
            "--rule" if verb == "ruled" => body["rule"] = json!(value()?),
            "--tool" if verb == "write" => body["tool"] = json!(value()?),
            flag if verb == "record" && flag_key(flag).is_some() => {
                let key = flag_key(flag).ok_or_else(usage)?;
                body[key] = json!(value()?);
            }
            flag if flag.starts_with("--") => return Err(usage()),
            word => words.push(word.to_string()),
        }
    }
    let mut words = words.into_iter();
    if takes_print {
        body["fingerprint"] = json!(words.next().ok_or_else(usage)?);
    }
    if let Some(word) = words.next() {
        let p = Path::new(&word);
        path = Some(if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        });
    }
    if words.next().is_some() {
        return Err(usage());
    }
    match verb {
        "write" => body["answer"] = json!("write"),
        "not-now" => body["answer"] = json!("not_now"),
        "never" => body["answer"] = json!("never"),
        "ruled" => {
            if body.get("rule").is_none() {
                return Err(usage());
            }
            body["answer"] = json!("ruled");
        }
        _ => {}
    }
    match path {
        Some(path) => body["path"] = json!(path.display().to_string()),
        None if op != ops::CHECKS_MISTAKES_LIST || body.get("fingerprint").is_some() => {
            body["path"] = json!(cwd.display().to_string());
        }
        None => {}
    }
    Ok(Args {
        op,
        body,
        json: json_out,
        socket,
    })
}

fn row_text(row: &Value) -> String {
    let num = |key: &str| row[key].as_u64().unwrap_or(0);
    let count = t::settings::checks_mistakes_count(num("count"), num("threshold"), num("sessions"));
    let line = format!(
        "{}  {}  {}  {}",
        row["fingerprint"].as_str().unwrap_or("?"),
        row["state"].as_str().unwrap_or("?"),
        count,
        row["project"].as_str().unwrap_or(""),
    );
    let more = [row["label"].as_str(), row["builder"]["error"].as_str()];
    more.into_iter()
        .flatten()
        .fold(line, |line, part| format!("{line}  {part}"))
}

pub fn text_for(reply: &Value) -> String {
    if let Some(list) = reply["mistakes"].as_array() {
        if list.is_empty() {
            return t::settings::checks_mistakes_none().to_string();
        }
        let mut lines: Vec<String> = list.iter().map(row_text).collect();
        if let [one] = list.as_slice() {
            if let Some(brief) = one["brief"].as_str() {
                lines.push(String::new());
                lines.push(brief.to_string());
            }
        }
        return lines.join("\n");
    }
    let mut lines = vec![row_text(&reply["mistake"])];
    if let Some(card) = reply["card"].as_str() {
        lines.push(t::settings::checks_mistakes_card(card));
    }
    if let Some(brief) = reply["brief"].as_str() {
        lines.push(t::settings::checks_mistakes_brief(brief));
    }
    lines.join("\n")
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

    fn p(args: &[&str]) -> Result<Args, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse(&args, Path::new("/work"))
    }

    #[test]
    fn list_is_the_default() {
        let a = p(&[]).unwrap();
        assert_eq!(a.op, ops::CHECKS_MISTAKES_LIST);
        assert_eq!(a.body, json!({}));
        let a = p(&["--fingerprint", "clippy:x", "--json"]).unwrap();
        assert_eq!(a.body, json!({"fingerprint": "clippy:x", "path": "/work"}));
        assert!(a.json);
        let a = p(&["list", "--source", "correction"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_MISTAKES_LIST);
        assert_eq!(a.body, json!({"source": "correction"}));
    }

    #[test]
    fn the_words_are_in_the_ftl_file() {
        let ftl = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("locales")
            .join("en")
            .join("mac")
            .join("settings.ftl");
        let text = std::fs::read_to_string(ftl).unwrap();
        for key in ["none", "count", "card", "brief"] {
            let line = format!("\nsettings-checks-mistakes-{key} = ");
            assert!(text.contains(&line), "{key}");
        }
    }

    #[test]
    fn text_comes_from_the_locale() {
        assert_eq!(
            text_for(&json!({"mistakes": []})),
            t::settings::checks_mistakes_none()
        );
        let row = json!({"fingerprint": "clippy:x", "state": "seen", "count": 2, "threshold": 3, "sessions": 1, "project": "/p"});
        let text = text_for(&json!({"mistake": row, "card": "c1", "brief": "/b.md"}));
        assert!(text.contains(&t::settings::checks_mistakes_count(2u64, 3u64, 1u64)));
        assert!(text.contains(&t::settings::checks_mistakes_card("c1")));
        assert!(text.contains(&t::settings::checks_mistakes_brief("/b.md")));
    }

    #[test]
    fn propose_and_answers_name_a_fingerprint() {
        let a = p(&["propose", "clippy:x"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_MISTAKES_PROPOSE);
        assert_eq!(a.body, json!({"fingerprint": "clippy:x", "path": "/work"}));
        assert!(p(&["propose"]).is_err());
        let a = p(&["not-now", "clippy:x", "/elsewhere"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_MISTAKES_ANSWER);
        assert_eq!(
            a.body,
            json!({"fingerprint": "clippy:x", "path": "/elsewhere", "answer": "not_now"})
        );
        assert!(p(&["ruled", "clippy:x"]).is_err());
        let a = p(&["ruled", "clippy:x", "--rule", "LINT-X"]).unwrap();
        assert_eq!(a.body["rule"], "LINT-X");
        let a = p(&["write", "clippy:x", "--tool", "agy"]).unwrap();
        assert_eq!(a.body["tool"], "agy");
        assert_eq!(a.body["answer"], "write");
        assert!(p(&["never", "clippy:x", "--tool", "agy"]).is_err());
    }

    #[test]
    fn record_takes_the_print_fields() {
        let a = p(&[
            "record",
            "--source",
            "review",
            "--category",
            "style",
            "--file",
            "src/a.rs",
            "--file-line",
            "9",
        ])
        .unwrap();
        assert_eq!(a.op, ops::CHECKS_MISTAKES_RECORD);
        assert_eq!(
            a.body,
            json!({"source": "review", "category": "style", "file": "src/a.rs", "fileLine": 9, "path": "/work"})
        );
        assert!(p(&["list", "--category", "x"]).is_err());
    }
}
