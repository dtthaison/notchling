use crate::contract::{self, Failure};
use crate::session_asks::{tool_word, DEFAULT_TOOL};
use crate::settings_cli::Flags;
use notchling_engine::contract::session_start::{self, Models, Start};
use notchling_engine::contract::Tool;
use notchling_local_api::ops;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::time::Duration;

const CALL_WAIT: Duration = Duration::from_secs(15);
const POLL_MS: u64 = 25_000;

pub const USAGE: &str = "Usage: notchling session new <folder> [--tool claude|codex|agy|agent|notchling] [--endpoint <name>] [--model <name>] [--effort <level>] [--mode plan|ask|edits] [--terminal] [--message <text>] [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session reply <id> <text> [--steer] [--as-text] [--as-command] [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session unsay <id> <outbox> [--json] [--socket <path>]\n       notchling session rename <id> <name> [--json] [--socket <path>]\n       notchling session stop <id> [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session interrupt <id> [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session remove <id> [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session resume <id> [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session continue <id> [--account <name>] [--model <name>] [--tool claude|codex|agy] [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session answer <id> --answers <json> [--question <json>] [--ask-id <id>] [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session command <id> <command> [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session dialog <id> --pick <1-9>|--dismiss [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session chrome <id> on|off [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session options <id> (<option> <value> | --model <name> | --mode <mode> | --effort <level>) [--reason <why>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]\n       notchling session reload <id|self> [--after-turn] [--json]\n       notchling session grants [end <id>] [--json] [--socket <path>]\n       notchling session commands (<id> | --tool <tool> --folder <dir> [--account <name>]) [--json] [--socket <path>]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    New,
    Reply,
    Unsay,
    Rename,
    Stop,
    Interrupt,
    Remove,
    Resume,
    Continue,
    Answer,
    Command,
    Dialog,
    Chrome,
    Options,
}

impl Verb {
    fn of(word: &str) -> Option<Verb> {
        match word {
            "new" => Some(Verb::New),
            "reply" => Some(Verb::Reply),
            "unsay" => Some(Verb::Unsay),
            "rename" => Some(Verb::Rename),
            "stop" => Some(Verb::Stop),
            "interrupt" => Some(Verb::Interrupt),
            "remove" => Some(Verb::Remove),
            "resume" => Some(Verb::Resume),
            "continue" => Some(Verb::Continue),
            "answer" => Some(Verb::Answer),
            "command" => Some(Verb::Command),
            "dialog" => Some(Verb::Dialog),
            "chrome" => Some(Verb::Chrome),
            "options" => Some(Verb::Options),
            _ => None,
        }
    }

    pub fn op(self) -> &'static str {
        match self {
            Verb::New => ops::SESSION_START,
            Verb::Reply => ops::SESSION_SAY,
            Verb::Unsay => ops::SESSION_UNSAY,
            Verb::Rename => ops::SESSION_RENAME,
            Verb::Stop | Verb::Interrupt => ops::SESSION_HALT,
            Verb::Remove => ops::SESSION_DISCARD,
            Verb::Resume => ops::SESSION_RESUME,
            Verb::Continue => ops::SESSION_CONTINUE,
            Verb::Answer => ops::SESSION_CHOOSE,
            Verb::Command => ops::SESSION_RUN,
            Verb::Dialog => ops::SESSION_PICK,
            Verb::Chrome => ops::SESSION_BROWSE,
            Verb::Options => ops::SESSION_TUNE,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub verb: Verb,
    pub target: String,
    pub text: Option<String>,
    pub model: Option<String>,
    pub fields: Map<String, Value>,
    pub json: bool,
    pub socket: Option<PathBuf>,
    pub flags: Flags,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut words: Vec<String> = Vec::new();
    let mut tail: Option<String> = None;
    let (mut json, mut socket, mut model, mut message) = (false, None, None, None);
    let (mut tool, mut endpoint, mut mode, mut effort) = (None, None, None, None);
    let mut account: Option<String> = None;
    let (mut answers, mut question, mut pick, mut dismiss) = (None, None, None, false);
    let mut ask_id: Option<String> = None;
    let (mut terminal, mut steer, mut as_text, mut as_command) = (false, false, false, false);
    let mut flags = Flags::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |flag: &str| match rest.next() {
            Some(v) if !v.is_empty() => Ok(v.clone()),
            _ => Err(format!("{flag} needs a value.\n{USAGE}")),
        };
        let seconds = |text: String, flag: &str| {
            text.parse::<u64>()
                .map_err(|_| format!("{flag} takes seconds.\n{USAGE}"))
        };
        match arg.as_str() {
            "--" => {
                let text: Vec<&str> = rest.by_ref().map(String::as_str).collect();
                tail = Some(text.join(" "));
            }
            "--reason" => flags.reason = Some(value("--reason")?),
            "--key" => flags.key = Some(value("--key")?),
            "--retry-of" => flags.retry_of = Some(value("--retry-of")?),
            "--model" => model = Some(value("--model")?),
            "--tool" => tool = Some(value("--tool")?),
            "--account" => account = Some(value("--account")?),
            "--endpoint" => endpoint = Some(value("--endpoint")?),
            "--mode" => mode = Some(value("--mode")?),
            "--effort" => effort = Some(value("--effort")?),
            "--message" => message = Some(value("--message")?),
            "--answers" => answers = Some(json_of(&value("--answers")?, "--answers")?),
            "--question" => question = Some(json_of(&value("--question")?, "--question")?),
            "--ask-id" => ask_id = Some(value("--ask-id")?),
            "--pick" => {
                pick = Some(
                    value("--pick")?
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (1..=9).contains(n))
                        .ok_or_else(|| format!("--pick takes 1 to 9.\n{USAGE}"))?,
                )
            }
            "--dismiss" => dismiss = true,
            "--terminal" => terminal = true,
            "--steer" => steer = true,
            "--as-text" => as_text = true,
            "--as-command" => as_command = true,
            "--wait" => flags.wait = true,
            "--no-wait" => flags.wait = false,
            "--dry-run" => flags.dry_run = true,
            "--timeout" => {
                flags.timeout = Duration::from_secs(seconds(value("--timeout")?, "--timeout")?)
            }
            "--expires-in" => {
                flags.expires_in = Some(seconds(value("--expires-in")?, "--expires-in")?)
            }
            "--json" => json = true,
            "--socket" => socket = Some(PathBuf::from(value("--socket")?)),
            "--help" | "-h" => return Err(USAGE.to_string()),
            other if other.starts_with("--") => {
                return Err(format!("Unknown option {other}.\n{USAGE}"))
            }
            _ => words.push(arg.clone()),
        }
    }
    let verb = words
        .first()
        .and_then(|w| Verb::of(w))
        .ok_or_else(|| USAGE.to_string())?;
    let mut chosen: Vec<(&str, String)> = Vec::new();
    if verb == Verb::Options {
        for (name, flag) in [
            ("model", model.take()),
            ("mode", mode.take()),
            ("effort", effort.take()),
        ] {
            chosen.extend(flag.map(|value| (name, value)));
        }
    }
    let (target, text) = match (verb, words.as_slice()) {
        (Verb::Reply, [_, id]) if tail.is_some() => (id.clone(), tail.clone()),
        (Verb::New, [_, folder]) if tail.is_some() => (folder.clone(), tail.clone()),
        (Verb::Command, [_, id]) if tail.is_some() => (id.clone(), tail.clone()),
        (Verb::Rename, [_, id]) if tail.is_some() => (id.clone(), tail.clone()),
        (Verb::Rename, [_, id, name]) => (id.clone(), Some(name.clone())),
        _ if tail.is_some() => return Err(USAGE.to_string()),
        (Verb::Reply, [_, id, text]) => (id.clone(), Some(text.clone())),
        (Verb::Unsay, [_, id, outbox]) => (id.clone(), Some(outbox.clone())),
        (Verb::New, [_, folder]) => (folder.clone(), message),
        (Verb::Stop | Verb::Interrupt | Verb::Remove | Verb::Resume | Verb::Continue, [_, id]) => {
            (id.clone(), None)
        }
        (Verb::Command, [_, id, command]) => (id.clone(), Some(command.clone())),
        (Verb::Answer | Verb::Dialog, [_, id]) => (id.clone(), None),
        (Verb::Chrome, [_, id, state]) if state == "on" || state == "off" => {
            (id.clone(), Some(state.clone()))
        }
        (Verb::Options, [_, id, option, value]) if chosen.is_empty() => {
            (id.clone(), Some(format!("{option}\n{value}")))
        }
        (Verb::Options, [_, id]) if chosen.len() == 1 => (
            id.clone(),
            Some(format!("{}\n{}", chosen[0].0, chosen[0].1)),
        ),
        _ => return Err(USAGE.to_string()),
    };
    let mut fields = Map::new();
    match verb {
        Verb::Answer => {
            let answers = answers.ok_or_else(|| format!("--answers is needed.\n{USAGE}"))?;
            fields.insert("answers".into(), answers);
            if let Some(question) = question.take() {
                let items = question.get("items").cloned().unwrap_or(question);
                fields.insert("question".into(), json!({"items": items}));
            }
            if let Some(ask) = ask_id.take() {
                fields.insert("askId".into(), json!(ask));
            }
        }
        Verb::Dialog => match (pick, dismiss) {
            (Some(number), false) => {
                fields.insert("number".into(), json!(number));
            }
            (None, true) => {
                fields.insert("dismiss".into(), json!(true));
            }
            _ => return Err(format!("Give --pick <1-9> or --dismiss.\n{USAGE}")),
        },
        Verb::Command => {
            fields.insert("command".into(), json!(text));
        }
        Verb::Chrome => {
            fields.insert("on".into(), json!(text.as_deref() == Some("on")));
        }
        Verb::Options => {
            let both = text.as_deref().unwrap_or_default();
            let (option, value) = both.split_once('\n').unwrap_or_default();
            fields.insert("option".into(), json!(option));
            fields.insert("value".into(), json!(value));
        }
        _ => {}
    }
    if ask_id.is_some() {
        return Err(format!("--ask-id only goes with session answer.\n{USAGE}"));
    }
    if steer && verb != Verb::Reply {
        return Err(format!("--steer only goes with session reply.\n{USAGE}"));
    }
    if steer {
        fields.insert("delivery".into(), json!("steer"));
    }
    if (as_text || as_command) && verb != Verb::Reply {
        return Err(format!(
            "--as-text and --as-command only go with session reply.\n{USAGE}"
        ));
    }
    if as_text && as_command {
        return Err(format!(
            "--as-text and --as-command can't go together.\n{USAGE}"
        ));
    }
    if as_command {
        fields.insert("asCommand".into(), json!(true));
    }
    if as_text {
        fields.insert("asText".into(), json!(true));
    }
    if effort.is_some() && verb != Verb::New {
        return Err(format!(
            "--effort only goes with session options and session new.\n{USAGE}"
        ));
    }
    let continuing = verb == Verb::Continue;
    if account.is_some() && !continuing {
        return Err(format!(
            "--account only goes with session continue.\n{USAGE}"
        ));
    }
    if continuing {
        if endpoint.is_some() || mode.is_some() || terminal {
            return Err(format!(
                "session continue takes --account, --model and --tool.\n{USAGE}"
            ));
        }
        if account.is_none() && model.is_none() && tool.is_none() {
            return Err(format!(
                "session continue needs --account, --model or --tool.\n{USAGE}"
            ));
        }
        if let Some(word) = &tool {
            if !matches!(word.as_str(), "claude" | "codex" | "agy" | "antigravity") {
                return Err(format!("--tool takes claude, codex or agy.\n{USAGE}"));
            }
        }
        if let Some(account) = account.take() {
            fields.insert("account".into(), json!(account));
        }
        if let Some(model) = model.take() {
            fields.insert("model".into(), json!(model));
        }
        if let Some(tool) = tool.take() {
            fields.insert("tool".into(), json!(tool));
        }
    }
    if model.is_some() && verb != Verb::New {
        return Err(format!("--model only goes with session new.\n{USAGE}"));
    }
    if (tool.is_some() || endpoint.is_some() || mode.is_some()) && verb != Verb::New {
        return Err(format!(
            "--tool, --endpoint and --mode only go with session new.\n{USAGE}"
        ));
    }
    if terminal && verb != Verb::New {
        return Err(format!("--terminal only goes with session new.\n{USAGE}"));
    }
    if verb == Verb::New {
        let start = Start {
            folder: target.clone(),
            message: text.clone(),
            model: model.clone(),
            effort: effort.clone(),
            mode: mode.clone(),
            endpoint: endpoint.clone(),
            terminal,
            trusts: false,
        };
        fits(tool.as_deref(), &start)?;
    }
    if let Some(tool) = tool {
        fields.insert("tool".into(), json!(tool));
    }
    if let Some(endpoint) = endpoint {
        fields.insert("endpoint".into(), json!(endpoint));
    }
    if let Some(mode) = mode {
        fields.insert("mode".into(), json!(mode));
    }
    if let Some(effort) = effort {
        fields.insert("effort".into(), json!(effort));
    }
    if terminal {
        fields.insert("terminal".into(), json!(true));
    }
    if target.is_empty() {
        return Err(USAGE.to_string());
    }
    Ok(Args {
        verb,
        target,
        text,
        model,
        fields,
        json,
        socket,
        flags,
    })
}

fn fits(word: Option<&str>, start: &Start) -> Result<(), String> {
    let word = word.unwrap_or(DEFAULT_TOOL);
    let tool = tool_word(word)
        .and_then(Tool::parse)
        .ok_or_else(|| format!("--tool takes claude, codex, agy or agent.\n{USAGE}"))?;
    let starter = session_start::of(tool);
    if starter.models() == Models::OfEndpoint && start.model.is_none() {
        return Err(format!("--tool {word} needs --model.\n{USAGE}"));
    }
    match session_start::misfit(starter, start) {
        Some(why) => Err(format!("{why}\n{USAGE}")),
        None => Ok(()),
    }
}

pub fn request_body(args: &Args) -> Value {
    let mut consent = Map::new();
    if let Some(reason) = &args.flags.reason {
        consent.insert("reason".into(), json!(reason));
    }
    if let Some(seconds) = args.flags.expires_in {
        consent.insert("expiresInMs".into(), json!(seconds.saturating_mul(1000)));
    }
    if let Some(key) = &args.flags.key {
        consent.insert("key".into(), json!(key));
    }
    if let Some(id) = &args.flags.retry_of {
        consent.insert("retryOf".into(), json!(id));
    }
    let mut body = match args.verb {
        Verb::New => {
            let mut body = json!({"folder": args.target});
            if let Some(model) = &args.model {
                body["model"] = json!(model);
            }
            if let Some(text) = &args.text {
                body["message"] = json!(text);
            }
            if let Some(map) = body.as_object_mut() {
                map.extend(args.fields.clone());
            }
            body
        }
        Verb::Reply => {
            let mut body = json!({"id": args.target, "text": args.text});
            if let Some(map) = body.as_object_mut() {
                map.extend(args.fields.clone());
            }
            body
        }
        Verb::Unsay => return json!({"id": args.target, "outbox": args.text}),
        Verb::Rename => return json!({"id": args.target, "name": args.text}),
        Verb::Stop => json!({"id": args.target, "how": "stop"}),
        Verb::Interrupt => json!({"id": args.target, "how": "interrupt"}),
        Verb::Remove | Verb::Resume => json!({"id": args.target}),
        _ => {
            let mut body = json!({"id": args.target});
            if let Some(map) = body.as_object_mut() {
                map.extend(args.fields.clone());
            }
            body
        }
    };
    body["consent"] = Value::Object(consent);
    if args.flags.dry_run {
        body["dryRun"] = json!(true);
    }
    body
}

fn json_of(text: &str, flag: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|_| format!("{flag} takes JSON.\n{USAGE}"))
}

pub fn done_line(verb: Verb, free: bool, session: &str) -> String {
    let tail = if free { "" } else { " (the user said yes)" };
    let what = match verb {
        Verb::New => "Started the session",
        Verb::Reply => "Sent the message",
        Verb::Unsay => "Took back the message",
        Verb::Rename => "Renamed the session",
        Verb::Stop => "Stopped the session",
        Verb::Interrupt => "Interrupted the session",
        Verb::Remove => "Removed the session",
        Verb::Resume => "Resumed the session",
        Verb::Continue => "Continued the session",
        Verb::Answer => "Answered the question in the session",
        Verb::Command => "Ran the command in the session",
        Verb::Dialog => "Answered the dialog of the session",
        Verb::Chrome => "Changed Chrome for the session",
        Verb::Options => "Set the option of the session",
    };
    if session.is_empty() {
        format!("{what}{tail}.")
    } else {
        format!("{what} {session}{tail}.")
    }
}

pub fn run(raw: &[String]) -> i32 {
    let json = contract::wants_json(raw);
    if raw.first().map(String::as_str) == Some("grants") {
        return grants(&raw[1..], json);
    }
    if raw.first().map(String::as_str) == Some("commands") {
        return commands(&raw[1..], json);
    }
    let args = match parse(raw) {
        Ok(a) => a,
        Err(message) if message == USAGE && raw.iter().any(|a| a == "--help" || a == "-h") => {
            println!("{USAGE}");
            return contract::OK;
        }
        Err(message) => return Failure::usage(message).report(json),
    };
    let op = args.verb.op();
    let end = match contract::deadline(args.flags.timeout, USAGE) {
        Ok(end) => end,
        Err(failure) => return failure.report(json),
    };
    let mut client = match contract::connect(args.socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    let first = match contract::call(&mut client, op, request_body(&args)) {
        Ok(reply) => reply,
        Err(failure) => return failure.report(json),
    };
    if !json && first.get("applies").and_then(Value::as_str) == Some("next_turn") {
        println!("The change takes effect on the next turn.");
    }
    if matches!(args.verb, Verb::Unsay | Verb::Rename) {
        if json {
            println!("{}", contract::pretty(&first));
        } else {
            println!("{}", done_line(args.verb, true, &args.target));
        }
        return contract::OK;
    }
    if first.get("free").and_then(Value::as_bool) == Some(true) {
        if let Some(failure) = crate::consent_cli::undelivered(&first, op) {
            return failure.report(json);
        }
        if json {
            println!("{}", contract::pretty(&first));
        } else {
            let id = first
                .pointer("/result/jobId")
                .and_then(Value::as_str)
                .or_else(|| first.get("session").and_then(Value::as_str))
                .unwrap_or("");
            println!("{}", done_line(args.verb, true, id));
        }
        return contract::OK;
    }
    if args.flags.dry_run {
        println!("{}", contract::pretty(&first));
        return contract::OK;
    }
    let request = first.get("request").cloned().unwrap_or(Value::Null);
    let id = request
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ask = |left: Duration| {
        let slice = contract::wait_slice(left, POLL_MS);
        (
            json!({"id": id, "waitMs": slice}),
            CALL_WAIT + Duration::from_millis(slice),
        )
    };
    let request = match contract::wait_while_pending(request, args.flags.wait, end, || {
        contract::call_through_restart(
            &mut client,
            args.socket.as_deref(),
            ops::CONSENT_GET,
            &ask,
            end,
        )
    }) {
        Ok(request) => request,
        Err(failure) => return failure.report(json),
    };
    if let Some(failure) = crate::consent_cli::failure_in(&request, op) {
        return failure.report(json);
    }
    if json {
        println!("{}", contract::pretty(&json!({"request": request})));
    } else {
        let session = request
            .pointer("/result/session")
            .or_else(|| request.pointer("/result/jobId"))
            .and_then(Value::as_str)
            .unwrap_or("");
        println!("{}", done_line(args.verb, false, session));
    }
    contract::OK
}

fn grants(rest: &[String], json: bool) -> i32 {
    let (mut words, mut socket) = (Vec::new(), None);
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => {}
            "--socket" => match rest.next() {
                Some(path) => socket = Some(PathBuf::from(path)),
                None => return Failure::usage(USAGE.to_string()).report(json),
            },
            word => words.push(word),
        }
    }
    let (op, body) = match words.as_slice() {
        [] => (ops::SESSION_GRANTS, json!({})),
        ["end", id] => (ops::SESSION_GRANTS_END, json!({"id": id})),
        _ => return Failure::usage(USAGE.to_string()).report(json),
    };
    let mut client = match contract::connect(socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, op, body) {
        Ok(reply) if json => println!("{}", contract::pretty(&reply)),
        Ok(reply) if op == ops::SESSION_GRANTS => println!("{}", grant_lines(&reply)),
        Ok(reply) => println!("Ended {}", reply["id"].as_str().unwrap_or_default()),
        Err(failure) => return failure.report(json),
    }
    contract::OK
}

fn commands_args(rest: &[String]) -> Result<(Value, Option<PathBuf>), String> {
    let (mut words, mut socket, mut tool, mut folder, mut account) =
        (Vec::new(), None, None, None, None);
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => {}
            "--socket" => match rest.next() {
                Some(path) => socket = Some(PathBuf::from(path)),
                None => return Err(USAGE.to_string()),
            },
            "--tool" => match rest.next() {
                Some(v) if !v.is_empty() => tool = Some(v.as_str()),
                _ => return Err(USAGE.to_string()),
            },
            "--folder" => match rest.next() {
                Some(v) if !v.is_empty() => folder = Some(v.as_str()),
                _ => return Err(USAGE.to_string()),
            },
            "--account" => match rest.next() {
                Some(v) if !v.is_empty() => account = Some(v.as_str()),
                _ => return Err(USAGE.to_string()),
            },
            other if other.starts_with("--") => return Err(USAGE.to_string()),
            word => words.push(word),
        }
    }
    let args = match (words.as_slice(), tool, folder, account) {
        ([id], None, None, None) => json!({"id": id}),
        ([], Some(tool), Some(folder), account) => {
            let mut body = json!({"tool": tool, "folder": folder});
            if let Some(account) = account {
                body["account"] = json!(account);
            }
            body
        }
        _ => return Err(USAGE.to_string()),
    };
    Ok((args, socket))
}

fn commands(rest: &[String], json: bool) -> i32 {
    if rest
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        println!("{USAGE}");
        return contract::OK;
    }
    let (args, socket) = match commands_args(rest) {
        Ok(parsed) => parsed,
        Err(usage) => return Failure::usage(usage).report(json),
    };
    let mut client = match contract::connect(socket.as_deref()) {
        Ok(c) => c,
        Err(failure) => return failure.report(json),
    };
    client.set_timeout(CALL_WAIT);
    match contract::call(&mut client, ops::SESSION_COMMANDS, args) {
        Ok(reply) if reply["reason"] == json!("no_session") => {
            return Failure::new(
                contract::FAILED,
                "no_session",
                "No session: commands are read for a verified session only.",
            )
            .with_op(ops::SESSION_COMMANDS)
            .report_with(json, &reply);
        }
        Ok(reply) if json => println!("{}", contract::pretty(&reply)),
        Ok(reply) => println!("{}", command_lines(&reply)),
        Err(failure) => return failure.report(json),
    }
    contract::OK
}

fn command_lines(reply: &Value) -> String {
    let rows: Vec<String> = reply["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let text = |key: &str| c[key].as_str().unwrap_or_default();
            let hint = c["argumentHint"]
                .as_str()
                .map(|hint| format!(" {hint}"))
                .unwrap_or_default();
            let route = match (text("route"), c["available"].as_bool()) {
                (_, Some(false)) => "not available".to_string(),
                ("option", _) => format!("sets {}", text("option")),
                ("app", _) => format!("app: {}", text("action")),
                (route, _) => match c["routeWithValue"].as_str() {
                    Some(with) => format!("{route}, {with} with a value"),
                    None => route.to_string(),
                },
            };
            format!(
                "/{}{hint}  [{route}]  {}",
                text("name"),
                text("description")
            )
        })
        .collect();
    if rows.is_empty() {
        "No commands.".to_string()
    } else {
        rows.join("\n")
    }
}

fn left(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    let (days, hours, minutes) = (minutes / 1_440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        format!("{days}d {hours}h")
    } else {
        format!("{hours}h {minutes}m")
    }
}

const UNTOLD: &str = "Notchling can't tell which session this is, so it lists none. \
                      Chat's Details Panel shows them.";

fn grant_lines(reply: &Value) -> String {
    let rows: Vec<String> = reply["grants"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            let text = |key: &str| g[key].as_str().unwrap_or_default();
            format!(
                "{}  {} {} -> {} ({})  ends in {}",
                text("id"),
                text("tool"),
                text("from"),
                text("to"),
                text("toName"),
                left(g["untilMs"].as_i64().unwrap_or_default() - crate::acting_ops::now_ms()),
            )
        })
        .collect();
    if rows.is_empty() && reply["verified"] == json!(false) {
        UNTOLD.to_string()
    } else if rows.is_empty() {
        "No grants.".to_string()
    } else {
        rows.join("\n")
    }
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cli_issue_558_tests.rs"]
mod issue_558_tests;
