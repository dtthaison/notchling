use super::deps::Deps;
use super::options::{deadline_ms, DEFAULT_TIMEOUT_SECS, DEPTH_VARIABLE};
use super::target::{Availability, DelegateTarget, Job, Reply};
use crate::ask::DEADLINE_VARIABLE;
use crate::catalog::Tool as CatalogTool;
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{Next, Stream, ToolSpawner};
use crate::words::delegate as words;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const ENDPOINTS_FILE: &str = "agent-endpoints.json";
pub const MODE_EDITS: &str = "edits";
pub const MODE_PLAN: &str = "plan";
pub const USAGE: &str = "Usage: notchling delegate agent --endpoint <name> --model <model> [--effort <level>] [--write] [--folder <dir>] [--timeout <seconds>] [--json] -- <prompt>";
pub const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const TICK: Duration = Duration::from_millis(50);

pub struct AgentCli {
    pub endpoint: String,
}

impl AgentCli {
    pub const NAME: &'static str = "agent";
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentJob {
    pub endpoint: String,
    pub job: Job,
    pub json: bool,
    pub no_checks: bool,
}

pub fn endpoints_file(deps: &Deps) -> Option<PathBuf> {
    deps.catalog_file
        .as_ref()
        .map(|f| f.with_file_name(ENDPOINTS_FILE))
}

pub fn endpoint_names(file: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    root.get("endpoints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("name").and_then(Value::as_str))
        .map(|name| name.trim().to_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

pub fn endpoint_known(file: Option<&Path>, endpoint: &str) -> bool {
    let wanted = endpoint.trim().to_lowercase();
    !wanted.is_empty() && file.is_some_and(|f| endpoint_names(f).contains(&wanted))
}

pub fn parse(args: &[String], cwd: &Path) -> Result<AgentJob, String> {
    let mut endpoint: Option<String> = None;
    let mut model: Option<String> = None;
    let mut effort: Option<String> = None;
    let mut folder: Option<String> = None;
    let mut timeout = Duration::from_secs(DEFAULT_TIMEOUT_SECS);
    let mut write = false;
    let mut json = false;
    let mut no_checks = false;
    let mut prompt: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            prompt = Some(args[i + 1..].join(" "));
            break;
        }
        match arg {
            "--write" => write = true,
            "--json" => json = true,
            "--no-checks" => no_checks = true,
            "--endpoint" | "--model" | "--effort" | "--folder" | "--timeout" => {
                let Some(value) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
                    return Err(words::agent_needs_value(arg));
                };
                match arg {
                    "--endpoint" => endpoint = Some(value.trim().to_string()),
                    "--model" => model = Some(value.trim().to_string()),
                    "--effort" => effort = Some(value.trim().to_lowercase()),
                    "--folder" => folder = Some(value.clone()),
                    _ => {
                        let seconds = value
                            .parse::<u64>()
                            .ok()
                            .filter(|s| *s > 0)
                            .ok_or_else(|| words::agent_bad_timeout().to_string())?;
                        timeout = Duration::from_secs(seconds);
                    }
                }
                i += 1;
            }
            other => return Err(words::agent_unknown_flag(other)),
        }
        i += 1;
    }
    let endpoint = endpoint
        .filter(|e| !e.is_empty())
        .ok_or_else(|| words::agent_needs_endpoint().to_string())?;
    let model = model
        .filter(|m| !m.is_empty())
        .ok_or_else(|| words::agent_needs_model().to_string())?;
    let prompt = prompt
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| words::agent_needs_prompt().to_string())?;
    let folder = match folder {
        Some(f) if Path::new(&f).is_absolute() => PathBuf::from(f),
        Some(f) => cwd.join(f),
        None => cwd.to_path_buf(),
    };
    Ok(AgentJob {
        endpoint,
        json,
        no_checks,
        job: Job {
            prompt,
            model: Some(model),
            effort,
            folder: folder.to_string_lossy().into_owned(),
            write,
            session: None,
            timeout,
            commands: Vec::new(),
        },
    })
}

const NO_TOOLS_FLAGS: [&str; 6] = [
    "--tools",
    "off",
    "--no-mcp",
    "--no-instructions",
    "--no-shared-skills",
    "--isolated",
];

pub fn arguments(endpoint: &str, job: &Job) -> Vec<String> {
    let mut args: Vec<String> = vec![
        AgentCli::NAME.into(),
        job.folder.clone(),
        "-p".into(),
        job.prompt.clone(),
        "--endpoint".into(),
        endpoint.to_string(),
    ];
    if let Some(model) = &job.model {
        args.push("--model".into());
        args.push(model.clone());
    }
    if let Some(effort) = &job.effort {
        args.push("--effort".into());
        args.push(effort.clone());
    }
    args.push("--mode".into());
    args.push(if job.write { MODE_EDITS } else { MODE_PLAN }.into());
    args.push("--fail-on-deny".into());
    args.push("--output-format".into());
    args.push("json".into());
    args.push("--timeout".into());
    args.push(job.timeout.as_secs().max(1).to_string());
    args
}

fn result_value(output: &str) -> Option<Value> {
    if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(output.trim()) {
        return Some(v);
    }
    output
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find(Value::is_object)
}

fn denial_text(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    ["command", "tool", "rule", "what", "reason"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .map(str::to_string)
        .or_else(|| v.is_object().then(|| v.to_string()))
}

pub fn reply_of(output: &str) -> Reply {
    let Some(root) = result_value(output) else {
        return Reply {
            error: Some(words::agent_no_result().to_string()),
            ..Reply::default()
        };
    };
    let text = |key: &str| root.get(key).and_then(Value::as_str).map(str::to_string);
    let tokens = root.get("usage").filter(|u| u.is_object()).map(|u| {
        let count = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        count("input") + count("output")
    });
    let denied: Vec<String> = root
        .get("denials")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(denial_text)
        .collect();
    let mut error = text("error").filter(|e| !e.is_empty());
    let any_denied = !denied.is_empty()
        || root.get("denied").and_then(Value::as_bool) == Some(true)
        || root
            .get("denied")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > 0);
    if error.is_none() && any_denied {
        error = Some(words::agent_denied(&denied.join(", ")));
    }
    Reply {
        session: text("session").filter(|s| !s.is_empty()),
        text: text("text").unwrap_or_default(),
        tokens,
        cost_usd: root.get("cost").and_then(Value::as_f64),
        error,
        denied,
    }
}

impl DelegateTarget for AgentCli {
    fn name(&self) -> &'static str {
        AgentCli::NAME
    }

    fn title(&self) -> &'static str {
        words::agent_title()
    }

    fn catalog_tool(&self) -> CatalogTool {
        CatalogTool::Notchling
    }

    fn availability(&self, deps: &Deps) -> Availability {
        if endpoint_known(endpoints_file(deps).as_deref(), &self.endpoint) {
            Availability::Ready
        } else {
            Availability::NoEndpoint(words::agent_no_endpoint(&self.endpoint))
        }
    }

    fn launch(&self, job: &Job, deps: &Deps) -> Option<TurnSpec> {
        let mut args = arguments(&self.endpoint, job);
        if deps.tools_off {
            args.extend(NO_TOOLS_FLAGS.iter().map(|flag| flag.to_string()));
        }
        Some(TurnSpec {
            program: deps.notchling_binary.clone(),
            args,
            cwd: job.folder.clone(),
            env: vec![
                ("NO_COLOR".into(), None),
                ("PATH".into(), Some(deps.path.clone())),
                (DEPTH_VARIABLE.into(), Some(deps.depth.to_string())),
                (
                    DEADLINE_VARIABLE.into(),
                    Some(deadline_ms(job.timeout).to_string()),
                ),
            ],
            own_group: true,
            stdin: None,
            keep_fd: None,
        })
    }

    fn keeps_tools_off(&self) -> bool {
        true
    }

    fn parse(&self, output: &str, _job: &Job, _deps: &Deps) -> Reply {
        reply_of(output)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ran {
    pub endpoint: String,
    pub model: Option<String>,
    pub reply: Reply,
    pub code: Option<String>,
    pub timed_out: bool,
    pub seconds: f64,
    pub checks: Option<String>,
}

impl Ran {
    pub fn new(endpoint: &str, job: &Job) -> Ran {
        Ran {
            endpoint: endpoint.to_string(),
            model: job.model.clone(),
            reply: Reply::default(),
            code: None,
            timed_out: false,
            seconds: 0.0,
            checks: None,
        }
    }

    pub fn exit_code(&self) -> i32 {
        if self.timed_out {
            124
        } else if self.reply.error.is_none() {
            0
        } else {
            1
        }
    }
}

pub fn render(ran: &Ran) -> String {
    let mut head = format!("{} ({}", words::agent_title(), ran.endpoint);
    if let Some(model) = &ran.model {
        head.push_str(&format!(", {model}"));
    }
    head.push(')');
    head.push_str(if ran.timed_out {
        ": timed out"
    } else if ran.reply.error.is_none() {
        ": done"
    } else {
        ": failed"
    });
    head.push_str(&format!(" in {:.0}s", ran.seconds));
    if let Some(t) = ran.reply.tokens {
        head.push_str(&format!(", {t} tokens"));
    }
    let mut lines = vec![head];
    if let Some(s) = &ran.reply.session {
        lines.push(format!("Session: {s}"));
    }
    if let Some(e) = &ran.reply.error {
        lines.push(format!("Error: {e}"));
        if let Some(code) = &ran.code {
            lines.push(words::error_code(code));
        }
    }
    if !ran.reply.text.is_empty() {
        lines.push(String::new());
        lines.push(ran.reply.text.clone());
    }
    lines.join("\n")
}

pub fn to_json(ran: &Ran) -> String {
    let mut v = json!({
        "tool": AgentCli::NAME,
        "ok": ran.exit_code() == 0,
        "endpoint": ran.endpoint,
        "seconds": ran.seconds.round() as i64,
        "reply": ran.reply.text,
        "denied": ran.reply.denied,
    });
    let fields = [
        ("model", ran.model.as_ref()),
        ("session", ran.reply.session.as_ref()),
        ("error", ran.reply.error.as_ref()),
        ("code", ran.code.as_ref()),
        ("checks", ran.checks.as_ref()),
    ];
    for (key, value) in fields {
        if let Some(value) = value {
            v[key] = json!(value);
        }
    }
    if let Some(t) = ran.reply.tokens {
        v["tokens"] = json!(t);
    }
    if let Some(cost) = ran.reply.cost_usd {
        v["costUsd"] = json!(cost);
    }
    if ran.timed_out {
        v["timedOut"] = json!(true);
    }
    v.to_string()
}

pub fn keep_tail(output: &mut String, cap: usize) {
    if output.len() <= cap {
        return;
    }
    let mut cut = output.len() - cap / 2;
    while !output.is_char_boundary(cut) {
        cut += 1;
    }
    let at_line_start = output.as_bytes()[cut - 1] == b'\n';
    let start = if at_line_start {
        cut
    } else {
        output[cut..]
            .find('\n')
            .map(|at| cut + at + 1)
            .filter(|start| *start < output.len())
            .unwrap_or(cut)
    };
    output.drain(..start);
}

pub fn execute(agent: &AgentJob, deps: &Deps, spawner: &dyn ToolSpawner) -> Ran {
    let started = Instant::now();
    let target = AgentCli {
        endpoint: agent.endpoint.clone(),
    };
    let job = &agent.job;
    let mut ran = Ran::new(&agent.endpoint, job);
    if let Availability::NoEndpoint(why) = target.availability(deps) {
        ran.reply.error = Some(why);
        ran.code = Some("no_endpoint".into());
        return ran;
    }
    if !Path::new(&job.folder).is_dir() {
        ran.reply.error = Some(words::agent_no_folder(&job.folder));
        return ran;
    }
    let Some(spec) = target.launch(job, deps) else {
        ran.reply.error = Some(words::agent_no_result().to_string());
        return ran;
    };
    let process = match spawner.spawn(&spec) {
        Ok(p) => p,
        Err(e) => {
            ran.reply.error = Some(e.to_string());
            return ran;
        }
    };
    let timed_out = Arc::new(AtomicBool::new(false));
    let (done_tx, done_rx) = channel::<()>();
    let watcher = {
        let (process, timed_out, stop) = (process.clone(), timed_out.clone(), deps.stop.clone());
        let limit = started + job.timeout;
        std::thread::spawn(move || loop {
            match done_rx.recv_timeout(TICK) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let late = Instant::now() >= limit;
            if late || stop.load(Ordering::SeqCst) {
                timed_out.store(late, Ordering::SeqCst);
                process.kill();
                return;
            }
        })
    };
    let mut output = String::new();
    let mut last_error: Option<String> = None;
    let exit = loop {
        match process.next() {
            Next::Line(line) => match line.stream {
                Stream::Out => {
                    output.push_str(&line.text);
                    output.push('\n');
                    keep_tail(&mut output, MAX_OUTPUT_BYTES);
                }
                Stream::Err => {
                    if !line.text.trim().is_empty() {
                        last_error = Some(line.text);
                    }
                }
            },
            Next::Exited(info) => break info,
        }
    };
    let _ = done_tx.send(());
    let _ = watcher.join();
    ran.seconds = started.elapsed().as_secs_f64();
    ran.timed_out = timed_out.load(Ordering::SeqCst) || exit.code == Some(124);
    ran.reply = target.parse(&output, job, deps);
    let failed = exit.signaled || exit.code.is_some_and(|c| c != 0);
    let unexplained =
        ran.reply.error.is_none() || ran.reply.error.as_deref() == Some(words::agent_no_result());
    if failed && unexplained && !ran.timed_out {
        ran.reply.error = Some(last_error.unwrap_or_else(|| {
            words::agent_exited(&exit.code.map_or_else(|| "-".into(), |c| c.to_string()))
        }));
    }
    if !ran.reply.denied.is_empty() {
        ran.code = Some("denied".into());
    }
    ran
}

pub fn command(
    args: &[String],
    cwd: &Path,
    deps: &Deps,
    spawner: &dyn ToolSpawner,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let agent = match parse(args, cwd) {
        Ok(agent) => agent,
        Err(message) => {
            let _ = writeln!(err, "{message}\n{USAGE}");
            return 2;
        }
    };
    let ran = execute(&agent, deps, spawner);
    let text = if agent.json {
        to_json(&ran)
    } else {
        render(&ran)
    };
    let _ = writeln!(out, "{text}");
    ran.exit_code()
}

#[cfg(test)]
#[path = "agent_target_tests.rs"]
mod tests;
