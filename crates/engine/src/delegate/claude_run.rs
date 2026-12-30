use super::builder_checks;
use super::claude_bare::{self, Proof};
use super::claude_jobs::JOB_VARIABLE;
use super::codex_run::watch;
use super::deps::Deps;
use super::handoff;
use super::options::{deadline_ms, Options, Tool, DEPTH_VARIABLE, READ_ONLY_VARIABLE};
use super::outcome::Outcome;
use crate::ask::DEADLINE_VARIABLE;
use crate::lanes::VARIABLE as CONFIG_DIR;
use crate::tools::codex::plan::{ExitInfo, TurnSpec};
use crate::tools::codex::process::{Next, Stream, ToolProcess};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub const NO_BINARY: &str = "Couldn't find the claude command. Install Claude Code first.";
pub const NO_ACCOUNT: &str =
    "Claude Code jobs run on an account that notchling delegate claude picks; start this one with that command.";
pub const NOT_TRACKED: &str =
    "Notchling couldn't record the Claude Code process, so it was stopped before it used the account.";
pub const NOTE_NO_COMMANDS: &str = "Notchling note: you may read and edit files, but you can't run commands in this job. Don't try: the caller builds, tests and commits.";
pub const NOTE_READ_ONLY: &str =
    "Notchling note: this job is read-only: don't edit files or run commands.";
pub const REFUSED_PREFIX: &str = "Needs a command it may not run: ";
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub const CARGO_TARGET_DIR: &str = "CARGO_TARGET_DIR";
pub const CARGO_INCREMENTAL: &str = "CARGO_INCREMENTAL";
const PLAN: &str = "plan";
const ACCEPT_EDITS: &str = "acceptEdits";
const MAX_ASKED: usize = 256;

pub fn note_with_commands(commands: &[String], fast: &[String], from: Option<&str>) -> String {
    let from = from
        .map(|file| format!(" {}", crate::words::delegate::builder_commands_from(file)))
        .unwrap_or_default();
    format!(
        "Notchling note: you may read and edit files, and run only these commands: {}.{from} Any other command is refused; leave it to the caller. {}",
        commands.join(", "),
        builder_checks::note(fast)
    )
}

pub fn footer(options: &Options) -> String {
    if !options.write {
        NOTE_READ_ONLY.to_string()
    } else if options.commands.is_empty() {
        NOTE_NO_COMMANDS.to_string()
    } else {
        let folder = Path::new(&options.folder);
        note_with_commands(
            &options.commands,
            &builder_checks::fast_of(folder, &options.commands),
            builder_checks::source_of(folder, &options.commands),
        )
    }
}

pub fn find_binary(home: &Path, path: &str, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let usual = [
        home.join(".local").join("bin").join("claude"),
        home.join(".claude").join("local").join("claude"),
        PathBuf::from("/opt/homebrew/bin/claude"),
        PathBuf::from("/usr/local/bin/claude"),
        home.join(".npm-global").join("bin").join("claude"),
    ];
    usual
        .into_iter()
        .chain(
            path.split(':')
                .filter(|dir| Path::new(dir).is_absolute())
                .map(|dir| Path::new(dir).join("claude")),
        )
        .find(|candidate| is_file(candidate))
}

pub const CLEAN_ARGS: [&str; 3] = ["--setting-sources", "project,local", "--strict-mcp-config"];

pub fn arguments(options: &Options) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-p".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
    ];
    let mut flag = |name: &str, value: &str| {
        args.push(name.to_string());
        args.push(value.to_string());
    };
    if let Some(model) = &options.model {
        flag("--model", model);
    }
    if let Some(effort) = &options.effort {
        flag("--effort", effort);
    }
    flag(
        "--permission-mode",
        if options.write { ACCEPT_EDITS } else { PLAN },
    );
    if let Some(session) = &options.session {
        flag("--resume", session);
    }
    if options.write {
        for command in &options.commands {
            flag("--allowedTools", &format!("Bash({command}:*)"));
        }
        if !options.commands.is_empty() {
            for pattern in super::command_scope::CLAUDE_DENIED {
                flag("--disallowedTools", pattern);
            }
        }
    }
    args
}

pub fn prompt_of(options: &Options) -> String {
    format!("{}\n\n{}", options.prompt, footer(options))
}

const WATCHER_WAIT: Duration = Duration::from_secs(10);
const STOP_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(10)
};

fn stop_within(process: &Arc<dyn ToolProcess>, wait: Duration) {
    process.kill();
    let (stopped_tx, stopped_rx) = channel::<()>();
    let draining = process.clone();
    std::thread::spawn(move || {
        while !matches!(draining.next(), Next::Exited(_)) {}
        let _ = stopped_tx.send(());
    });
    let _ = stopped_rx.recv_timeout(wait);
}

const OTHER_LOGINS: [&str; 9] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "AWS_BEARER_TOKEN_BEDROCK",
    "ANTHROPIC_FOUNDRY_API_KEY",
];

pub fn scrubbed_names(present: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut names: Vec<String> = OTHER_LOGINS
        .into_iter()
        .chain(notchling_platform::caller_env::SESSION_VARIABLES)
        .map(String::from)
        .collect();
    for name in present {
        if name.starts_with("CLAUDE_CODE_") && name.contains("SESSION") && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub fn spec(options: &Options, deps: &Deps, program: PathBuf) -> TurnSpec {
    spec_with(
        options,
        deps,
        program,
        std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()),
    )
}

pub fn spec_with(
    options: &Options,
    deps: &Deps,
    program: PathBuf,
    present: impl IntoIterator<Item = String>,
) -> TurnSpec {
    let config = deps
        .claude_target
        .as_ref()
        .and_then(|target| target.config_dir.clone());
    let job = deps
        .claude_target
        .as_ref()
        .map(|target| target.job.clone())
        .filter(|job| !job.is_empty());
    let mut env: Vec<(String, Option<String>)> = vec![
        ("NO_COLOR".into(), None),
        ("PATH".into(), Some(deps.path.clone())),
        (DEPTH_VARIABLE.into(), Some(deps.depth.to_string())),
        (
            DEADLINE_VARIABLE.into(),
            Some(deadline_ms(options.timeout).to_string()),
        ),
        (CONFIG_DIR.into(), config),
        (JOB_VARIABLE.into(), job),
        (
            READ_ONLY_VARIABLE.into(),
            (!options.write).then(|| "1".to_string()),
        ),
    ];
    env.extend(scrubbed_names(present).into_iter().map(|name| (name, None)));
    if options.write {
        env.push((
            CARGO_TARGET_DIR.into(),
            super::build_target::dir_for(&options.folder),
        ));
        env.push((CARGO_INCREMENTAL.into(), Some("0".into())));
    }
    let (args, stdin) = if deps.tools_off {
        env.push((claude_bare::NO_ATTACHMENTS.into(), Some("1".into())));
        (
            claude_bare::arguments(options),
            claude_bare::prompt_of(options),
        )
    } else {
        let mut args = arguments(options);
        if deps.clean {
            args.extend(CLEAN_ARGS.iter().map(|a| a.to_string()));
        }
        (args, prompt_of(options))
    };
    TurnSpec {
        program,
        args,
        cwd: options.folder.clone(),
        env,
        own_group: true,
        stdin: Some(stdin),
        keep_fd: None,
    }
}

#[derive(Default)]
pub struct Seen {
    pub session: Option<String>,
    pub model: Option<String>,
    pub reply: String,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub failed: Option<String>,
    pub api_error: Option<String>,
    pub asked: HashMap<String, String>,
    pub asked_order: VecDeque<String>,
    pub refused: Option<String>,
    pub before_hook: Option<String>,
    pub hooked: bool,
    pub said_after_hook: bool,
}

impl Seen {
    fn stop_hook(&mut self, blocked: bool) {
        if self.before_hook.is_none() && !self.reply.is_empty() {
            self.before_hook = Some(self.reply.clone());
        }
        self.hooked = true;
        if blocked {
            self.said_after_hook = false;
        }
    }

    fn said(&mut self, text: String) {
        if self.hooked {
            self.said_after_hook = true;
        }
        self.reply = text;
    }

    pub fn kept_reply(&self) -> String {
        match &self.before_hook {
            Some(answer) if self.said_after_hook && *answer != self.reply => {
                format!("{answer}\n\n{}", self.reply)
            }
            _ => self.reply.clone(),
        }
    }
}

fn word<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn is_stop_hook(root: &Value) -> bool {
    let stop_event = |v: &Value| {
        [
            "hook_event",
            "hook_event_name",
            "hookEvent",
            "hookEventName",
        ]
        .iter()
        .any(|key| word(v, key) == "Stop")
    };
    match word(root, "type") {
        "system" => {
            let subtype = word(root, "subtype");
            subtype.starts_with("stop_hook") || (subtype.contains("hook") && stop_event(root))
        }
        "attachment" => root.get("attachment").is_some_and(stop_event),
        "user" => {
            let content = root.get("message").and_then(|m| m.get("content"));
            let feedback = |t: &str| t.trim_start().starts_with("Stop hook feedback");
            match content {
                Some(Value::String(text)) => feedback(text),
                Some(Value::Array(parts)) => parts
                    .iter()
                    .any(|p| word(p, "type") == "text" && feedback(word(p, "text"))),
                _ => false,
            }
        }
        _ => false,
    }
}

fn hook_blocks(root: &Value) -> bool {
    let block = |v: &Value| word(v, "decision") == "block" || word(v, "outcome") == "blocking";
    match word(root, "type") {
        "user" => true,
        "attachment" => root.get("attachment").is_some_and(block),
        _ => block(root),
    }
}

fn is_refusal(text: &str) -> bool {
    text.trim_start()
        .starts_with("Claude requested permissions to use")
        && text.contains("haven't granted")
}

fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.as_str().or_else(|| p.get("text").and_then(Value::as_str)))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn note_tool_use(part: &Value, seen: &mut Seen) {
    let Some(id) = part.get("id").and_then(Value::as_str) else {
        return;
    };
    let name = part.get("name").and_then(Value::as_str).unwrap_or("a tool");
    let asked = if name == "Bash" {
        part.get("input")
            .and_then(|i| i.get("command"))
            .and_then(Value::as_str)
            .unwrap_or(name)
    } else {
        name
    };
    while seen.asked.len() >= MAX_ASKED {
        let Some(oldest) = seen.asked_order.pop_front() else {
            seen.asked.clear();
            break;
        };
        seen.asked.remove(&oldest);
    }
    if seen
        .asked
        .insert(id.to_string(), asked.to_string())
        .is_none()
    {
        seen.asked_order.push_back(id.to_string());
    }
}

fn note_tool_result(part: &Value, seen: &mut Seen) {
    if seen.refused.is_some() || part.get("is_error").and_then(Value::as_bool) != Some(true) {
        return;
    }
    if !is_refusal(&result_text(part.get("content"))) {
        return;
    }
    let asked = part
        .get("tool_use_id")
        .and_then(Value::as_str)
        .and_then(|id| seen.asked.get(id))
        .cloned();
    seen.refused = Some(asked.unwrap_or_else(|| "a tool".into()));
}

pub fn asked_to_sign_in(error: &str) -> bool {
    !error.starts_with(REFUSED_PREFIX) && crate::transcript::login::run_says_signed_out(error)
}

pub fn read_event(line: &str, seen: &mut Seen) {
    let Ok(root) = serde_json::from_str::<Value>(line.trim()) else {
        return;
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(String::from);
    let id = text(&root, "session_id").filter(|id| !id.is_empty());
    if is_stop_hook(&root) {
        seen.stop_hook(hook_blocks(&root));
    }
    match text(&root, "type").as_deref() {
        Some("system") => {
            if text(&root, "subtype").as_deref() == Some("init") {
                seen.model = text(&root, "model").or_else(|| seen.model.take());
                if id.is_some() {
                    seen.session.clone_from(&id);
                }
            }
        }
        Some("assistant") => {
            let parts = root
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array);
            let said: String = parts
                .into_iter()
                .flatten()
                .filter(|p| text(p, "type").as_deref() == Some("text"))
                .filter_map(|p| text(p, "text"))
                .collect::<Vec<_>>()
                .join("\n");
            if !said.is_empty() {
                seen.said(said);
            }
            for part in parts.into_iter().flatten() {
                if text(part, "type").as_deref() == Some("tool_use") {
                    note_tool_use(part, seen);
                }
            }
        }
        Some("user") => {
            let parts = root
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array);
            for part in parts.into_iter().flatten() {
                if text(part, "type").as_deref() == Some("tool_result") {
                    note_tool_result(part, seen);
                }
            }
        }
        Some("result") => {
            let failed = root.get("is_error").and_then(Value::as_bool) == Some(true)
                || text(&root, "subtype").is_some_and(|s| s.starts_with("error"));
            let result = text(&root, "result").filter(|r| !r.is_empty());
            seen.api_error = text(&root, "api_error").filter(|_| failed);
            if failed {
                seen.failed = Some(
                    result
                        .clone()
                        .or_else(|| text(&root, "subtype"))
                        .unwrap_or_else(|| "Claude Code reported an error.".into()),
                );
            }
            if let Some(result) = result {
                seen.reply = result;
            }
            if let Some(usage) = root.get("usage").filter(|u| u.is_object()) {
                let count = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
                seen.tokens = Some(count("input_tokens") + count("output_tokens"));
            }
            if let Some(cost) = root.get("total_cost_usd").and_then(Value::as_f64) {
                seen.cost_usd = Some(cost);
            }
        }
        _ => {}
    }
    if seen.session.is_none() {
        seen.session = id;
    }
}

pub fn run(options: &Options, deps: &Deps) -> Outcome {
    let started = Instant::now();
    let mut o = Outcome::new(Tool::Claude);
    o.session = options.session.clone();
    o.model = options.model.clone();
    o.effort = options.effort.clone();
    o.account = deps.claude_target.as_ref().map(|t| t.named());
    o.account_label = deps.claude_target.as_ref().and_then(|t| t.label());
    if deps.tools_off && claude_bare::asks_for_more(options) {
        o.error = Some(claude_bare::NEEDS_NOTHING.into());
        return o;
    }
    if deps.claude_target.is_none() {
        o.error = Some(NO_ACCOUNT.into());
        o.code = Some(super::outcome::NO_ACCOUNT.into());
        return o;
    }
    let Some(claude) = &deps.claude_binary else {
        o.error = Some(NO_BINARY.into());
        return o;
    };
    if let Some(effort) = options.effort.as_deref().filter(|e| !EFFORTS.contains(e)) {
        o.error = Some(format!(
            "--effort {effort} isn't a level Claude Code takes."
        ));
        return o;
    }
    let mut options = options.clone();
    options.prompt = handoff::brief(
        &handoff::with_rules(&options.prompt, options.write, !options.commands.is_empty()),
        options.timeout,
        SystemTime::now(),
    );
    let options = &options;
    let turn = spec(options, deps, claude.clone());
    let process = match deps.claude.spawn(&turn) {
        Ok(p) => p,
        Err(e) => {
            o.error = Some(e.0);
            return o;
        }
    };
    let timed_out = Arc::new(AtomicBool::new(false));
    let (finished_tx, finished_rx) = channel::<()>();
    let (watched_tx, watched_rx) = channel::<()>();
    {
        let (process, timed_out, deps) = (process.clone(), timed_out.clone(), deps.clone());
        let timeout = options.timeout;
        std::thread::spawn(move || {
            watch(process, &deps, timeout, timed_out, finished_rx);
            let _ = watched_tx.send(());
        });
    }
    let mut over_while_reporting = false;
    if let (Some(report), Some(target)) = (&deps.claude_started, &deps.claude_target) {
        let tracked = process.pid().is_some_and(|pid| report(target, pid));
        over_while_reporting = timed_out.load(Ordering::SeqCst);
        let ending = deps.stop.load(Ordering::SeqCst) || over_while_reporting;
        if !tracked && !ending {
            stop_within(&process, STOP_WAIT);
            drop(finished_tx);
            let _ = watched_rx.recv_timeout(WATCHER_WAIT);
            o.error = Some(NOT_TRACKED.into());
            o.seconds = started.elapsed().as_secs_f64();
            if let Some(done) = &deps.claude_done {
                done(target, &o);
            }
            return o;
        }
    }
    let mut seen = Seen {
        session: options.session.clone(),
        ..Seen::default()
    };
    let mut stderr_line: Option<String> = None;
    let mut quota_error: Option<String> = None;
    let mut known: Option<String> = options.session.clone();
    let mut proof = deps.tools_off.then(Proof::default);
    let exit: Option<ExitInfo> = loop {
        match process.next() {
            Next::Line(line) => match line.stream {
                Stream::Out => {
                    if proof.as_mut().is_some_and(|p| !p.admits(&line.text)) {
                        break None;
                    }
                    read_event(&line.text, &mut seen);
                    if known != seen.session {
                        known.clone_from(&seen.session);
                        if let (Some(recorder), Some(session)) = (&deps.recorder, &known) {
                            recorder.session_known(
                                session,
                                options.model.as_deref(),
                                options.effort.as_deref(),
                            );
                        }
                    }
                    if seen.refused.is_some() {
                        break None;
                    }
                }
                Stream::Err => {
                    if deps.reply_limits && super::quota::detect(&line.text).is_some() {
                        quota_error = Some(line.text);
                    } else if line.text.contains("rror") {
                        stderr_line = Some(line.text);
                    }
                }
            },
            Next::Exited(info) => break Some(info),
        }
    };
    let timed_out_before = timed_out.load(Ordering::SeqCst);
    drop(finished_tx);
    let _ = watched_rx.recv_timeout(WATCHER_WAIT);
    if exit.is_none() {
        stop_within(&process, STOP_WAIT);
    }
    let code = exit.as_ref().and_then(|e| e.code);

    let broken = proof.as_ref().is_some_and(Proof::broken);
    let unproven = proof.as_ref().is_some_and(Proof::missing);
    if !broken && !unproven {
        o.reply = seen.kept_reply();
    }
    o.session = seen.session;
    o.model = o.model.or(seen.model);
    o.tokens = seen.tokens;
    o.cost_usd = seen.cost_usd;
    o.timed_out = if exit.is_none() {
        timed_out_before
    } else {
        timed_out.load(Ordering::SeqCst) && !(over_while_reporting && code == Some(0))
    };
    if o.timed_out {
        o.error = Some(format!("Stopped after {} s.", options.timeout.as_secs()));
    } else if let Some(error) = quota_error {
        o.error = Some(error);
    } else if let Some(refused) = seen.refused {
        o.error = Some(format!("{REFUSED_PREFIX}{refused}"));
    } else if let Some(error) = seen.failed {
        o.error = Some(error);
        o.api_error = seen.api_error;
    } else if broken {
        o.error = Some(claude_bare::KEPT_TOOLS.into());
    } else if code != Some(0) {
        o.stderr_only = stderr_line.is_some();
        o.error = Some(stderr_line.unwrap_or_else(|| match code {
            Some(code) => format!("Claude Code exited with code {code}."),
            None => "Claude Code was stopped.".into(),
        }));
    } else if unproven {
        o.error = Some(claude_bare::KEPT_TOOLS.into());
    }
    o.seconds = started.elapsed().as_secs_f64();
    o.wrapped_up = handoff::wrapped_up(&o, options.timeout);
    if let (Some(done), Some(target)) = (&deps.claude_done, &deps.claude_target) {
        done(target, &o);
    }
    o
}

#[cfg(test)]
#[path = "claude_run_tests.rs"]
mod tests;
