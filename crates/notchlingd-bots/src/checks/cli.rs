use crate::contract::{self, Failure};
use crate::jobs_cli::{consent_of, scan_with_flags, through_card};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

#[path = "queue_cli.rs"]
mod queue_cli;

pub const USAGE: &str = "Usage: notchling checks scan|scorecard|config [<path>] [--json] [--socket <path>]\n       notchling checks ci [--path <folder>] [--json] [--socket <path>]\n       notchling checks offers [<path>] [--json] [--socket <path>]\n       notchling checks run [<path>] [--set <name>] [--json] [--socket <path>]\n       notchling checks approve [<path>] --set <name> --hash <sha256> [--json] [--socket <path>]\n       notchling checks request-approval [<path>] --set <name> [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       request-approval puts a card in front of the user showing the set, its steps and the files hashed; Approve approves exactly that hash, and an agent never approves a set itself\n       notchling checks gate [status|on|off|pause|resume|set|request-off|request-pause|request-resume] …\n       notchling checks features [draft|propose] …\n       notchling checks queue [--json] [--socket <path>]";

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
        Some("offers") => ops::CHECKS_OFFERS_LIST,
        Some("ci") => ops::CHECKS_CI,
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
            "--set"
                if op != ops::CHECKS_SCAN
                    && op != ops::CHECKS_SCORECARD
                    && op != ops::CHECKS_OFFERS_LIST
                    && op != ops::CHECKS_CI =>
            {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                parsed.set = Some(value.clone());
            }
            "--path" if op == ops::CHECKS_CI && parsed.path.is_none() => {
                let value = rest.next().ok_or_else(|| USAGE.to_string())?;
                let path = Path::new(value);
                parsed.path = Some(if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    cwd.join(path)
                });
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
    if parsed.op != ops::CHECKS_SCORECARD
        && parsed.op != ops::CHECKS_OFFERS_LIST
        && parsed.path.is_none()
    {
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
        if let Some(from) = set["approvedFrom"].as_str() {
            out.push_str(&format!(
                "  {}\n",
                notchling_locale::inbox::checks_approved_from(from)
            ));
        }
        if let Some(from) = set["wouldReuseFrom"].as_str() {
            out.push_str(&format!(
                "  {}\n",
                notchling_locale::inbox::checks_would_reuse_from(from)
            ));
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

pub fn offers_text(reply: &Value) -> String {
    let offers = reply["offers"].as_array().cloned().unwrap_or_default();
    if offers.is_empty() {
        return "No projects waiting to set up checks.".to_string();
    }
    let mut out = String::new();
    for offer in &offers {
        let project = offer["project"].as_str().unwrap_or("?");
        let missing = &offer["missing"];
        let mut needs: Vec<String> = missing["sets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| format!("approve {s}"))
            .collect();
        if missing["writeFile"] == json!(true) {
            needs.insert(0, "write .notchling/checks.json".to_string());
        }
        if missing["gate"] == json!(true) {
            needs.push("gate on".to_string());
        }
        if missing["hook"] == json!(true) {
            needs.push("Stop hook".to_string());
        }
        out.push_str(&format!("{project}  {}\n", needs.join(", ")));
        out.push_str(&format!(
            "  set up: notchling checks setup {project} --reason <text>\n"
        ));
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

pub const BY_HAND: &str =
    r#"{"version":1,"sets":{"fast":{"steps":[{"id":"test","run":["<program>","<argument>"]}]}}}"#;

fn by_hand_text(card: &Value, out: &mut String) {
    let kinds: Vec<String> = card["seen"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|k| format!("{} {}", k["kind"].as_str().unwrap_or("?"), k["files"]))
        .collect();
    if kinds.is_empty() {
        return;
    }
    out.push_str(&format!(
        "Files seen: {}\n\
         To name the build and test commands by hand, write .notchling/checks.json:\n\
         \x20 {BY_HAND}\n\
         then ask the user to approve it: notchling checks request-approval {} --set fast\n",
        kinds.join(", "),
        card["project"]
            .as_str()
            .map(notchling_engine::lanes::quote)
            .unwrap_or_else(|| "<path>".to_string()),
    ));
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
    if stacks.is_empty() {
        by_hand_text(card, out);
    }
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
        ops::CHECKS_CI => crate::checks_ci::text(reply),
        ops::CHECKS_RUN => run_text(reply),
        ops::CHECKS_OFFERS_LIST => offers_text(reply),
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

pub const ASK_OWN: [&str; 1] = ["--set"];

pub fn ask_body(args: &[String], cwd: &Path) -> Result<(Value, crate::jobs_cli::Scanned), String> {
    let scanned = scan_with_flags(args.get(1..).unwrap_or_default(), USAGE, &ASK_OWN, &[])?;
    let Some(set) = scanned.one("set").map(str::to_string) else {
        return Err(USAGE.to_string());
    };
    let path = match scanned.words.as_slice() {
        [] => cwd.to_path_buf(),
        [word] if Path::new(word).is_absolute() => PathBuf::from(word),
        [word] => cwd.join(word),
        _ => return Err(USAGE.to_string()),
    };
    let mut body =
        json!({"path": path.display().to_string(), "set": set, "consent": consent_of(&scanned)});
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

fn ask(args: &[String]) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match ask_body(args, &cwd) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    through_card(
        ops::CHECKS_APPROVAL_REQUEST,
        body,
        &scanned,
        USAGE,
        |reply, _| {
            let set = reply
                .pointer("/result/set")
                .and_then(Value::as_str)
                .unwrap_or("the set");
            format!("Done: {set} is approved on this Mac (the user said yes).")
        },
    )
}

pub const SETUP_USAGE: &str = "Usage: notchling checks setup [<path>] [--file <checks.json>] [--retries <1-5>] [--warm on|off] [--parts <ids>] [--no-jobs] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       notchling checks gate request-off [<path>] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       one card asks the user to write .notchling/checks.json when missing, approve and run its sets, turn on Gate on Stop with feedback for all tools, and install Claude Code's Stop hook, plus fitting upgrade jobs as tickable parts; turning the gate off also needs a card";

pub const SETUP_OWN: [&str; 4] = ["--file", "--retries", "--warm", "--parts"];
pub const SETUP_FLAGS: [&str; 1] = ["--no-jobs"];

fn read_check_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    const MAX: u64 = 256 * 1024;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX {
        return Err(format!("{} is over 256 KiB", path.display()));
    }
    String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", path.display()))
}

pub fn setup_body(
    args: &[String],
    cwd: &Path,
    off: bool,
) -> Result<(Value, crate::jobs_cli::Scanned), String> {
    let own: &[&str] = if off { &[] } else { &SETUP_OWN };
    let flags: &[&str] = if off { &[] } else { &SETUP_FLAGS };
    let scanned = scan_with_flags(args, SETUP_USAGE, own, flags)?;
    if scanned.flags.reason.as_deref().is_none_or(str::is_empty) {
        return Err(SETUP_USAGE.to_string());
    }
    let path = match scanned.words.as_slice() {
        [] => cwd.to_path_buf(),
        [word] if Path::new(word).is_absolute() => PathBuf::from(word),
        [word] => cwd.join(word),
        _ => return Err(SETUP_USAGE.to_string()),
    };
    let mut body = json!({"path": path.display().to_string(), "consent": consent_of(&scanned)});
    if !off {
        body["withParts"] = json!(true);
    }
    if let Some(raw_parts) = scanned.one("parts") {
        let ids: Vec<String> = raw_parts
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect();
        if ids.is_empty() {
            return Err(SETUP_USAGE.to_string());
        }
        body["parts"] = json!(ids);
    }
    if scanned.one("no-jobs").is_some() {
        body["noJobs"] = json!(true);
    }
    if let Some(file) = scanned.one("file") {
        let file_path = if Path::new(file).is_absolute() {
            PathBuf::from(file)
        } else {
            cwd.join(file)
        };
        body["file"] = json!(read_check_file(&file_path)?);
    }
    if let Some(n) = scanned.one("retries") {
        let n: u64 = n.parse().map_err(|_| SETUP_USAGE.to_string())?;
        body["retries"] = json!(n);
    }
    match scanned.one("warm") {
        None => {}
        Some("on") => body["warm"] = json!(true),
        Some("off") => body["warm"] = json!(false),
        Some(_) => return Err(SETUP_USAGE.to_string()),
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

pub(super) fn setup_done_text(reply: &Value, off: bool) -> String {
    if off {
        return "Done: Gate on Stop is off for this project (the user said yes).".to_string();
    }
    if let Some(parts) = reply.pointer("/result/parts").and_then(Value::as_array) {
        let partly = reply.pointer("/result/partlyDone") == Some(&json!(true))
            || parts
                .iter()
                .any(|p| matches!(p["state"].as_str(), Some("pending" | "skipped" | "failed")));
        let head = if partly {
            "Partly done: the user said yes."
        } else {
            "Done: the user said yes."
        };
        let line = parts
            .iter()
            .map(|p| {
                let id = p["id"].as_str().unwrap_or("?");
                let state = p["state"].as_str().unwrap_or("?");
                let reason = p["reason"].as_str().filter(|s| !s.is_empty());
                let error = p["error"].as_str().filter(|s| !s.is_empty());
                match (reason, error) {
                    (Some(reason), Some(error)) => format!("{id}: {state} ({reason}): {error}"),
                    (Some(reason), None) => format!("{id}: {state} ({reason})"),
                    (None, Some(error)) => format!("{id}: {state}: {error}"),
                    (None, None) => format!("{id}: {state}"),
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        if reply.pointer("/result/pendingGate") == Some(&json!(true)) {
            let failed = reply
                .pointer("/result/failedStep")
                .and_then(Value::as_str)
                .unwrap_or("check");
            let lines = reply
                .pointer("/result/firstLines")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|l| format!("\n  {l}"))
                        .collect::<String>()
                })
                .unwrap_or_default();
            return format!(
                "{head} {line}. {failed} failed; the gate stays off until those sets pass.{lines}"
            );
        }
        return format!("{head} {line}");
    }
    let steps = reply
        .pointer("/result/steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .map(|s| {
                    let what = s["step"].as_str().unwrap_or("?");
                    let set = s["set"]
                        .as_str()
                        .map(|n| format!(" {n}"))
                        .unwrap_or_default();
                    let state = if s["pending"] == json!(true) {
                        "waiting for pass"
                    } else if s["ok"] == json!(true) {
                        "done"
                    } else {
                        "failed"
                    };
                    format!("{what}{set}: {state}")
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    if reply.pointer("/result/pendingGate") == Some(&json!(true)) {
        let failed = reply
            .pointer("/result/failedStep")
            .and_then(Value::as_str)
            .unwrap_or("check");
        let lines = reply
            .pointer("/result/firstLines")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|l| format!("\n  {l}"))
                    .collect::<String>()
            })
            .unwrap_or_default();
        return format!(
            "Done: the user said yes. {steps}. {failed} failed; the gate stays off until those sets pass.{lines}"
        );
    }
    format!("Done: the user said yes. {steps}")
}

pub fn setup(args: &[String], off: bool) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match setup_body(args, &cwd, off) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    let op = if off {
        ops::CHECKS_GATE_REQUEST_OFF
    } else {
        ops::CHECKS_SETUP_REQUEST
    };
    through_card(op, body, &scanned, SETUP_USAGE, move |reply, _| {
        setup_done_text(reply, off)
    })
}

pub const GATE_ASK_USAGE: &str = "Usage: notchling checks gate set [<path>] [--retries <1-5>] [--on-timeout pass|block] [--feedback codex|antigravity=on|off] [--warm on|off] --reason <text> [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       notchling checks gate request-pause|request-resume [<path>] [--session <id>] [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]\n       a change to your own project's gate that only holds the agent harder (more retries, block on timeout) applies at once; anything else, or a pause, asks the user on one card; an agent pauses and resumes only its own session; resuming is free; a pause needs --reason";

const GATE_SET_OWN: [&str; 4] = ["--retries", "--on-timeout", "--feedback", "--warm"];
const GATE_PAUSE_OWN: [&str; 1] = ["--session"];

fn on_off(word: &str) -> Result<bool, String> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(GATE_ASK_USAGE.to_string()),
    }
}

pub fn gate_ask_body(
    args: &[String],
    cwd: &Path,
    pause: Option<bool>,
) -> Result<(Value, crate::jobs_cli::Scanned), String> {
    let own: &[&str] = match pause {
        Some(_) => &GATE_PAUSE_OWN,
        None => &GATE_SET_OWN,
    };
    let scanned = scan_with_flags(args, GATE_ASK_USAGE, own, &[])?;
    if pause != Some(false) && scanned.flags.reason.as_deref().is_none_or(str::is_empty) {
        return Err(GATE_ASK_USAGE.to_string());
    }
    let path = match scanned.words.as_slice() {
        [] => None,
        [word] if Path::new(word).is_absolute() => Some(PathBuf::from(word)),
        [word] => Some(cwd.join(word)),
        _ => return Err(GATE_ASK_USAGE.to_string()),
    };
    let mut body = json!({"consent": consent_of(&scanned)});
    match pause {
        Some(paused) => {
            body["paused"] = json!(paused);
            if let Some(session) = scanned.one("session") {
                body["session"] = json!(session);
            }
            if let Some(path) = path {
                body["path"] = json!(path.display().to_string());
            }
        }
        None => {
            let path = path.unwrap_or_else(|| cwd.to_path_buf());
            body["path"] = json!(path.display().to_string());
            if let Some(n) = scanned.one("retries") {
                let n: u64 = n.parse().map_err(|_| GATE_ASK_USAGE.to_string())?;
                body["maxRetries"] = json!(n);
            }
            match scanned.one("on-timeout") {
                None => {}
                Some(word @ ("pass" | "block")) => body["onTimeout"] = json!(word),
                Some(_) => return Err(GATE_ASK_USAGE.to_string()),
            }
            for pair in scanned.all("feedback") {
                let (tool, state) = pair
                    .split_once('=')
                    .ok_or_else(|| GATE_ASK_USAGE.to_string())?;
                body["feedback"][tool] = json!(on_off(state)?);
            }
            if let Some(word) = scanned.one("warm") {
                body["warmStart"] = json!(on_off(word)?);
            }
        }
    }
    if scanned.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    Ok((body, scanned))
}

pub fn gate_ask(args: &[String], pause: Option<bool>) -> i32 {
    let json = contract::wants_json(args);
    let cwd = std::env::current_dir().unwrap_or_default();
    let (body, scanned) = match gate_ask_body(args, &cwd, pause) {
        Ok(parts) => parts,
        Err(m) => return Failure::usage(m).report(json),
    };
    let op = match pause {
        Some(_) => ops::CHECKS_GATE_REQUEST_PAUSE,
        None => ops::CHECKS_GATE_REQUEST_SET,
    };
    through_card(op, body, &scanned, GATE_ASK_USAGE, move |_, free| {
        let text = match (pause, free) {
            (Some(false), _) => "Done: Gate on Stop holds this session again.",
            (Some(true), _) => "Done: Gate on Stop is paused for the session (the user said yes).",
            (None, true) => "Done: the change only holds the agent harder, so it applied at once.",
            (None, false) => "Done: Gate on Stop's settings changed (the user said yes).",
        };
        text.to_string()
    })
}

pub fn run(args: &[String]) -> i32 {
    if args.first().is_some_and(|a| a == "setup") {
        return setup(&args[1..], false);
    }
    if args.first().is_some_and(|a| a == "gate") && args.get(1).is_some_and(|a| a == "request-off")
    {
        return setup(&args[2..], true);
    }
    if args.first().is_some_and(|a| a == "gate") {
        match args.get(1).map(String::as_str) {
            Some("set") => return gate_ask(&args[2..], None),
            Some("request-pause") => return gate_ask(&args[2..], Some(true)),
            Some("request-resume") => return gate_ask(&args[2..], Some(false)),
            _ => {}
        }
    }
    if args.first().is_some_and(|a| a == "nightly") {
        return crate::checks_nightly::cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "queue") {
        return queue_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "gate") {
        return crate::checks_gate_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "features") {
        return crate::checks_features_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "mistakes") {
        return crate::checks_mistakes_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "corrections") {
        return crate::checks_corrections_cli::run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "eval" || a == "evals") {
        return crate::checks_evals_cli::run(args);
    }
    if args.first().is_some_and(|a| a == "upgrades") {
        return crate::checks_upgrades_cli::run(true, &args[1..]);
    }
    if args.first().is_some_and(|a| a == "upgrade") {
        return crate::checks_upgrades_cli::run(false, &args[1..]);
    }
    let json = contract::wants_json(args);
    if args.first().map(String::as_str) == Some("request-approval") {
        return ask(args);
    }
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
#[path = "cli_tests.rs"]
mod checks_cli_tests;
