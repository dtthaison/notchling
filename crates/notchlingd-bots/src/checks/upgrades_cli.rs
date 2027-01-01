use crate::contract::{self, Failure};
use notchling_local_api::ops;
use notchling_locale as t;
use notchling_work::checks::item_title;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "Usage: notchling checks upgrades [<path>] [--json] [--socket <path>]\n       notchling checks upgrade <job> [<path>] [--json] [--socket <path>]\n       notchling checks upgrade start|not-now|open <job> [<path>] [--tool codex|agy|claude] [--json] [--socket <path>]\n       notchling checks upgrade pr <job> [<path>] [--json] [--socket <path>]";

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

pub fn parse(list: bool, args: &[String], cwd: &Path) -> Result<Args, String> {
    let mut rest = args.iter().peekable();
    let answer = match rest.peek().map(|s| s.as_str()) {
        Some("start") if !list => {
            rest.next();
            Some("start")
        }
        Some("not-now") if !list => {
            rest.next();
            Some("not_now")
        }
        Some("open") if !list => {
            rest.next();
            Some("open")
        }
        Some("pr") if !list => {
            rest.next();
            Some("pr")
        }
        _ => None,
    };
    let op = match (list, answer) {
        (true, _) => ops::CHECKS_UPGRADES_LIST,
        (false, Some("pr")) => ops::CHECKS_UPGRADES_PULL,
        (false, Some(_)) => ops::CHECKS_UPGRADES_ANSWER,
        (false, None) => ops::CHECKS_UPGRADES_START,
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
            "--tool" if answer == Some("start") => body["tool"] = json!(value()?),
            flag if flag.starts_with("--") => return Err(usage()),
            word => words.push(word.to_string()),
        }
    }
    let mut words = words.into_iter();
    if !list {
        body["job"] = json!(words.next().ok_or_else(usage)?);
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
    if let Some(answer) = answer.filter(|a| *a != "pr") {
        body["answer"] = json!(answer);
    }
    Ok(Args {
        op,
        body,
        json: json_out,
        socket,
    })
}

pub(crate) fn waits_text(row: &Value) -> Option<&'static str> {
    (row["waitsFor"] == "sessions").then(t::chat::acting_off)
}

fn run_text(row: &Value) -> String {
    let error = row["error"].as_str().or(row["builder"]["error"].as_str());
    let mut line = vec![
        row["job"].as_str().unwrap_or("?"),
        row["state"].as_str().unwrap_or("?"),
    ];
    let more = [row["builder"]["branch"].as_str(), error, waits_text(row)];
    line.extend(more.into_iter().flatten().filter(|s| !s.is_empty()));
    line.join("  ")
}

fn setup_text(setup: &Value, runs: &[Value]) -> String {
    let jobs = setup["jobs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let ready = jobs
        .iter()
        .filter(|j| matches!(j["state"].as_str(), Some("filled" | "landed")))
        .count()
        .to_string();
    let id = setup["consentId"].as_str().unwrap_or("?");
    let project = setup["project"].as_str().unwrap_or("?");
    let total = jobs.len() as u64;
    let mut line = vec![match setup["ended"] == true {
        true => t::settings::checks_upgrades_setup_ended(total, id, project, &ready),
        false => t::settings::checks_upgrades_setup_working(total, id, project, &ready),
    }];
    line.extend(setup["branch"].as_str().map(str::to_string));
    if let Some(number) = setup["pull"].as_u64() {
        line.push(t::settings::checks_upgrades_pull(&number.to_string()));
        let on_it = |run: &&Value| {
            let same = run["project"] == project && run["builder"]["pull"] == number;
            same && run["state"] == "filled"
        };
        let held = runs.iter().filter(on_it).count() as u64;
        line.extend((held > 1).then(|| t::settings::checks_upgrades_pull_put_off(held)));
    }
    line.join("  ")
}

fn all_put_off(reply: &Value) -> Option<String> {
    let with_it = reply["alsoPutOff"].as_array()?.iter();
    let number = reply["upgrade"]["builder"]["pull"].as_u64()?.to_string();
    let pressed = reply["upgrade"]["job"].as_str();
    let jobs: Vec<&str> = pressed
        .into_iter()
        .chain(with_it.filter_map(Value::as_str))
        .collect();
    Some(t::settings::checks_upgrades_all_put_off(
        jobs.len() as u64,
        &number,
        &jobs.join(", "),
    ))
}

pub fn text_for(reply: &Value) -> String {
    let runs = reply["runs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let setups: Vec<String> = reply["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|setup| setup_text(setup, runs))
        .collect();
    let with_setups = |mut lines: Vec<String>| {
        if !lines.is_empty() && !setups.is_empty() {
            lines.push(String::new());
        }
        lines.extend(setups.iter().cloned());
        lines.join("\n")
    };
    let waiting = reply["waiting"].as_array().cloned().unwrap_or_default();
    if let Some(jobs) = reply["jobs"].as_array() {
        let mut lines: Vec<String> = jobs
            .iter()
            .map(|j| {
                format!(
                    "{}  {}  {}",
                    j["id"].as_str().unwrap_or("?"),
                    j["item"]
                        .as_str()
                        .map(|i| item_title(i).unwrap_or(i))
                        .unwrap_or("?"),
                    j["size"].as_str().unwrap_or("?"),
                )
            })
            .collect();
        if lines.is_empty() && runs.is_empty() && waiting.is_empty() {
            lines.push(t::settings::checks_upgrades_none().to_string());
        }
        if !runs.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.extend(runs.iter().map(run_text));
        }
        if !waiting.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.extend(waiting.iter().map(run_text));
        }
        return with_setups(lines);
    }
    if let Some(runs) = reply["runs"].as_array() {
        let mut lines: Vec<String> = runs.iter().map(run_text).collect();
        if !waiting.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.extend(waiting.iter().map(run_text));
        }
        return with_setups(lines);
    }
    let mut lines = vec![run_text(&reply["upgrade"])];
    if let Some(number) = reply["upgrade"]["builder"]["pull"].as_u64() {
        let number = number.to_string();
        lines.push(match reply["upgrade"]["state"] == "declined" {
            true => t::settings::checks_upgrades_pull_stays(&number),
            false => t::settings::checks_upgrades_pull(&number),
        });
    }
    if let Some(url) = reply["upgrade"]["pullUrl"].as_str() {
        lines.push(url.to_string());
    }
    lines.extend(all_put_off(reply));
    match (reply["card"].as_str(), reply["files"].as_u64()) {
        (Some(card), Some(_)) => lines.push(t::settings::checks_upgrades_pull_asked(card)),
        (Some(card), None) => lines.push(t::settings::checks_upgrades_card(card)),
        _ => {}
    }
    lines.join("\n")
}

pub fn run(list: bool, args: &[String]) -> i32 {
    let json_out = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = match parse(list, args, &cwd) {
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

    fn p(list: bool, args: &[&str]) -> Result<Args, String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse(list, &args, Path::new("/work"))
    }

    #[test]
    fn upgrades_lists_for_the_folder() {
        let a = p(true, &["--json"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_UPGRADES_LIST);
        assert_eq!(a.body, json!({"path": "/work"}));
        assert!(a.json);
        let a = p(true, &["app"]).unwrap();
        let app = Path::new("/work").join("app").display().to_string();
        assert_eq!(a.body, json!({ "path": app }));
        assert!(p(true, &["start", "x"]).is_err());
    }

    #[test]
    fn upgrade_asks_on_a_card_and_answers_start_or_decline() {
        let a = p(false, &["rust.cargo-deny"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_UPGRADES_START);
        assert_eq!(a.body, json!({"job": "rust.cargo-deny", "path": "/work"}));
        let a = p(
            false,
            &["start", "rust.cargo-deny", "/p", "--tool", "codex"],
        )
        .unwrap();
        assert_eq!(a.op, ops::CHECKS_UPGRADES_ANSWER);
        assert_eq!(
            a.body,
            json!({"job": "rust.cargo-deny", "path": "/p", "answer": "start", "tool": "codex"})
        );
        let a = p(false, &["not-now", "rust.cargo-deny"]).unwrap();
        assert_eq!(a.body["answer"], "not_now");
        let a = p(false, &["pr", "rust.cargo-deny", "/p"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_UPGRADES_PULL);
        assert_eq!(a.body, json!({"job": "rust.cargo-deny", "path": "/p"}));
        let a = p(false, &["open", "rust.cargo-deny"]).unwrap();
        assert_eq!(a.op, ops::CHECKS_UPGRADES_ANSWER);
        assert_eq!(a.body["answer"], "open");
        assert!(p(false, &["pr", "rust.cargo-deny", "--tool", "codex"]).is_err());
        assert!(p(false, &[]).is_err());
        assert!(p(false, &["rust.cargo-deny", "--tool", "codex"]).is_err());
    }

    #[test]
    fn each_setup_gets_one_line() {
        let job = |state: &str| json!({"job": "rust.x", "state": state});
        let reply = json!({"runs": [], "waiting": [], "setups": [
            {"consentId": "c2", "project": "web", "ended": false, "jobs": [job("waiting")]},
            {"consentId": "c1", "project": "api", "ended": true, "jobs": [job("filled"), job("failed"), job("landed")]},
        ]});
        let working = t::settings::checks_upgrades_setup_working(1u64, "c2", "web", "0");
        let ended = t::settings::checks_upgrades_setup_ended(3u64, "c1", "api", "2");
        assert!(working.contains("web"), "{working}");
        assert!(ended.contains("api"), "{ended}");
        assert_eq!(text_for(&reply), format!("{working}\n{ended}"));
        let mut listed = reply.clone();
        listed["jobs"] = json!([]);
        listed["runs"] = json!([{"job": "rust.x", "state": "filled"}]);
        assert_eq!(
            text_for(&listed),
            format!("rust.x  filled\n\n{working}\n{ended}")
        );
    }

    #[test]
    fn text_comes_from_the_locale() {
        assert_eq!(
            text_for(&json!({"jobs": [], "runs": []})),
            t::settings::checks_upgrades_none()
        );
        let text = text_for(&json!({"upgrade": {"job": "rust.x", "state": "asked"}, "card": "c1"}));
        assert!(text.contains(&t::settings::checks_upgrades_card("c1")));
        let jobs =
            json!({"jobs": [{"id": "rust.cargo-deny", "item": "dependency-policy", "size": "S"}]});
        assert!(text_for(&jobs).contains(t::settings::checks_item_dependency_policy()));
        assert!(text.starts_with("rust.x  asked"));
        let asked = text_for(
            &json!({"upgrade": {"job": "rust.x", "state": "filled"}, "card": "c2", "files": 3}),
        );
        assert!(asked.contains(&t::settings::checks_upgrades_pull_asked("c2")));
        let opened = text_for(
            &json!({"upgrade": {"job": "rust.x", "state": "filled", "builder": {"pull": 9}, "pullUrl": "https://github.com/o/r/pull/9"}}),
        );
        assert!(opened.contains(&t::settings::checks_upgrades_pull("9")));
        assert!(opened.contains("https://github.com/o/r/pull/9"));
        let put_off = text_for(
            &json!({"upgrade": {"job": "rust.x", "state": "declined", "builder": {"pull": 9}}}),
        );
        let stays = t::settings::checks_upgrades_pull_stays("9");
        assert_eq!(put_off, format!("rust.x  declined\n{stays}"));
        let waiting = text_for(
            &json!({"jobs": [], "runs": [], "waiting": [{"job": "rust.rustfmt", "state": "waiting"}]}),
        );
        assert_eq!(waiting, "rust.rustfmt  waiting");
        let refused = text_for(&json!({"runs": [
            {"job": "rust.x", "state": "failed", "error": "it moved"},
            {"job": "rust.y", "state": "failed", "builder": {"branch": "agent/y", "error": "it broke"}},
        ]}));
        assert_eq!(
            refused,
            "rust.x  failed  it moved\nrust.y  failed  agent/y  it broke"
        );
    }
}
