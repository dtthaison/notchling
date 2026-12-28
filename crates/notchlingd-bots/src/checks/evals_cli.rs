use crate::contract::{self, Failure};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks evals [<path>] [--json] [--socket <path>]\n       notchling checks eval list [<path>] [--json] [--socket <path>]\n       notchling checks eval [run] <id> [<path>] [--trials <5-20>] [--json] [--socket <path>]\n       notchling checks eval show <run> [--json] [--socket <path>]\n       notchling checks eval stop <run> [--json] [--socket <path>]\n       eval runs the same task with and without the eval's subject; an agent's run waits for the user's Run It on an Inbox card, since it spends tokens";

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
    let op = match rest.next().map(String::as_str) {
        Some("evals") => ops::CHECKS_EVALS_LIST,
        Some("eval") => {
            let sub = match rest.peek().map(|s| s.as_str()) {
                Some("list") => Some(ops::CHECKS_EVALS_LIST),
                Some("run") => Some(ops::CHECKS_EVALS_RUN),
                Some("show") => Some(ops::CHECKS_EVALS_SHOW),
                Some("stop") => Some(ops::CHECKS_EVALS_STOP),
                _ => None,
            };
            if sub.is_some() {
                rest.next();
            }
            sub.unwrap_or(ops::CHECKS_EVALS_RUN)
        }
        _ => return Err(usage()),
    };
    let mut body = json!({});
    let mut json_out = false;
    let mut socket = None;
    let mut words: Vec<String> = Vec::new();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(usage);
        match arg.as_str() {
            "--json" => json_out = true,
            "--socket" => socket = Some(PathBuf::from(value()?)),
            "--trials" if op == ops::CHECKS_EVALS_RUN => {
                let n: u64 = value()?.parse().map_err(|_| usage())?;
                body["trials"] = json!(n);
            }
            flag if flag.starts_with("--") => return Err(usage()),
            word => words.push(word.to_string()),
        }
    }
    let mut words = words.into_iter();
    if matches!(op, ops::CHECKS_EVALS_SHOW | ops::CHECKS_EVALS_STOP) {
        body["run"] = json!(words.next().ok_or_else(usage)?);
        if words.next().is_some() {
            return Err(usage());
        }
        return Ok(Args {
            op,
            body,
            json: json_out,
            socket,
        });
    }
    if op == ops::CHECKS_EVALS_RUN {
        body["eval"] = json!(words.next().ok_or_else(usage)?);
    }
    let path = match words.next() {
        Some(word) if Path::new(&word).is_absolute() => PathBuf::from(word),
        Some(word) => cwd.join(word),
        None => cwd.to_path_buf(),
    };
    if words.next().is_some() {
        return Err(usage());
    }
    body["path"] = json!(path.display().to_string());
    Ok(Args {
        op,
        body,
        json: json_out,
        socket,
    })
}

fn run_line(run: &Value) -> String {
    let verdict = run["verdict"]
        .as_str()
        .unwrap_or_else(|| run["state"].as_str().unwrap_or("?"));
    let pass = |arm: &str| {
        let r = &run["results"][arm];
        format!(
            "{}/{}",
            r["pass"].as_u64().unwrap_or(0),
            r["trials"].as_u64().unwrap_or(0)
        )
    };
    let mut line = format!(
        "{}  {}  {}  {}",
        run["eval"].as_str().unwrap_or("?"),
        run["run"].as_str().unwrap_or(""),
        verdict,
        t::settings::checks_evals_arms(&pass("with"), &pass("without")),
    );
    if let Some(tokens) = run["cost"]["tokens"].as_u64().filter(|n| *n > 0) {
        line.push_str(&format!("  {}", t::settings::checks_evals_tokens(tokens)));
    }
    if run["checked"] == Value::Bool(false) && run["judged"] == Value::Bool(true) {
        line.push_str(&format!("  {}", t::settings::checks_evals_judged()));
    }
    if let Some(fp) = run["fingerprint"].as_str() {
        line.push_str(&format!("  {fp}"));
    }
    line
}

pub fn text_for(reply: &Value) -> String {
    if let Some(run) = reply.get("run") {
        let mut lines = vec![run_line(run)];
        for arm in ["with", "without"] {
            let r = &run["results"][arm];
            if r.is_null() {
                continue;
            }
            let mut line = t::settings::checks_evals_arm_line(
                arm,
                &r["pass"].as_u64().unwrap_or(0).to_string(),
                &r["trials"].as_u64().unwrap_or(0).to_string(),
                r["tokens"].as_u64().unwrap_or(0),
                &r["secs"].as_f64().unwrap_or(0.0).to_string(),
            );
            if let Some(score) = r["score"].as_f64() {
                line.push_str(&format!(
                    " · {}",
                    t::settings::checks_evals_score(&score.to_string())
                ));
            }
            lines.push(format!("  {line}"));
        }
        if let Some(card) = run["card"].as_str().filter(|_| run["state"] == "asked") {
            lines.push(t::settings::checks_evals_card(card));
        }
        if reply["alreadyEnded"] == Value::Bool(true) {
            lines.push(t::settings::checks_evals_already_ended(
                run["state"].as_str().unwrap_or("?"),
            ));
        } else if reply["stopped"] == Value::Bool(true) {
            lines.push(t::settings::checks_evals_stopped().to_string());
        }
        return lines.join("\n");
    }
    let mut lines: Vec<String> = Vec::new();
    for found in reply["evals"].as_array().into_iter().flatten() {
        let id = found["id"].as_str().unwrap_or("?");
        match found["error"].as_str() {
            Some(error) => lines.push(format!("{id}  error: {error}")),
            None => lines.push(format!(
                "{id}  {}",
                found["eval"]["subject"].as_str().unwrap_or("")
            )),
        }
    }
    if lines.is_empty() {
        lines.push(t::settings::checks_evals_none().to_string());
    }
    let runs: Vec<String> = reply["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(run_line)
        .collect();
    if !runs.is_empty() {
        lines.push(String::new());
        lines.extend(runs);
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
    fn evals_lists_and_eval_runs_one() {
        let a = p(&["evals", "--json"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_LIST);
        assert_eq!(a.body, json!({"path": "/work"}));
        assert!(a.json);
        let a = p(&["eval", "no-comments", "app", "--trials", "7"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_RUN);
        let app = Path::new("/work").join("app").display().to_string();
        assert_eq!(
            a.body,
            json!({"eval": "no-comments", "path": app, "trials": 7})
        );
        assert!(p(&["eval"]).is_err());
        assert!(p(&["evals", "--trials", "3"]).is_err());
        assert!(p(&["eval", "x", "--trials", "many"]).is_err());
        assert!(p(&["eval", "x", "/a", "/b"]).is_err());
    }

    #[test]
    fn eval_list_run_and_show_name_their_ops() {
        let a = p(&["eval", "list", "--json"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_LIST);
        assert_eq!(a.body, json!({"path": "/work"}));
        let a = p(&["eval", "run", "list"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_RUN);
        assert_eq!(a.body["eval"], "list");
        let a = p(&["eval", "show", "ev_1", "--json"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_SHOW);
        assert_eq!(a.body, json!({"run": "ev_1"}));
        assert!(a.json);
        assert!(p(&["eval", "show"]).is_err());
        assert!(p(&["eval", "show", "a", "b"]).is_err());
        assert!(p(&["eval", "show", "a", "--trials", "5"]).is_err());
        let a = p(&["eval", "stop", "ev_1", "--json"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_EVALS_STOP);
        assert_eq!(a.body, json!({"run": "ev_1"}));
        assert!(a.json);
        assert!(p(&["eval", "stop"]).is_err());
        assert!(p(&["eval", "stop", "a", "b"]).is_err());
        assert!(p(&["eval", "stop", "a", "--trials", "5"]).is_err());
    }

    #[test]
    fn a_stopped_or_already_ended_reply_says_so() {
        let stopped = json!({
            "run": {"eval": "x", "run": "ev_1", "state": "stopped", "results": {}},
            "stopped": true,
            "alreadyEnded": false
        });
        assert!(text_for(&stopped).contains(t::settings::checks_evals_stopped()));
        let ended = json!({
            "run": {"eval": "x", "run": "ev_1", "state": "done", "verdict": "keep", "results": {}},
            "stopped": false,
            "alreadyEnded": true
        });
        assert!(text_for(&ended).contains(&t::settings::checks_evals_already_ended("done")));
    }

    #[test]
    fn a_shown_run_lists_each_arm_with_its_cost_and_score() {
        let run = json!({"eval": "x", "run": "ev_1", "state": "done", "verdict": "harmful",
            "results": {"with": {"pass": 1, "trials": 5, "tokens": 900, "secs": 12.5, "score": 4.5},
                        "without": {"pass": 5, "trials": 5, "tokens": 800, "secs": 10.0}}});
        let text = text_for(&json!({"run": run}));
        assert!(text.contains("harmful"));
        assert!(text.contains(&t::settings::checks_evals_arm_line(
            "with", "1", "5", 900u64, "12.5"
        )));
        assert!(text.contains(&t::settings::checks_evals_arm_line(
            "without", "5", "5", 800u64, "10"
        )));
        assert!(text.contains(&t::settings::checks_evals_score("4.5")));
    }

    #[test]
    fn a_judge_only_run_says_judged_not_checked() {
        let run = json!({"eval": "x", "run": "ev_1", "state": "done", "verdict": "unclear",
            "checked": false, "judged": true,
            "results": {"with": {"pass": 0, "trials": 5}, "without": {"pass": 0, "trials": 5}}});
        let text = text_for(&json!({"run": run}));
        assert!(text.contains(t::settings::checks_evals_judged()));
        let checked = json!({"eval": "x", "run": "ev_1", "state": "done", "verdict": "keep",
            "checked": true, "judged": true, "results": {}});
        assert!(!text_for(&json!({"run": checked})).contains(t::settings::checks_evals_judged()));
    }

    #[test]
    fn text_comes_from_the_locale() {
        assert_eq!(
            text_for(&json!({"evals": [], "runs": []})),
            t::settings::checks_evals_none()
        );
        let run =
            json!({"eval": "x", "run": "ev_1", "state": "asked", "card": "c1", "results": {}});
        let text = text_for(&json!({"run": run}));
        assert!(text.contains(&t::settings::checks_evals_card("c1")));
        let done = json!({"eval": "x", "run": "ev_1", "state": "done", "verdict": "keep",
            "results": {"with": {"pass": 5, "trials": 5}, "without": {"pass": 2, "trials": 5}},
            "cost": {"tokens": 1200}});
        let text = text_for(&json!({"evals": [], "runs": [done]}));
        assert!(text.contains("keep"));
        assert!(text.contains(&t::settings::checks_evals_arms("5/5", "2/5")));
        assert!(text.contains(&t::settings::checks_evals_tokens(1200u64)));
    }
}
