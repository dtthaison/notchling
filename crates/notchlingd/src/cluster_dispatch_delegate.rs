use crate::acting_ops::bad;
use crate::cluster_node::DELEGATE_WAIT;
use crate::contract::{self, Failure};
use crate::delegate_cli;
use crate::layout::Layout;
use notchling_engine::cluster::shell_job::CODEX_DELEGATE;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::followup;
use notchling_engine::delegate::options::{
    self, take_machine, to_args, Parsed, Tool, MAX_REMOTE_TIMEOUT_SECS,
};
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::record::{self, Delegation, Recorder};
use notchling_local_api::{ops, ApiError, Client, ClientError, ClientKind};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

pub const OUTPUT_CAP: usize = 256 * 1024;
const NESTED_DEPTH: &str = "1";

pub trait DelegateRunner: Send + Sync {
    fn run(&self, args: &[String]) -> (i32, String, String);

    fn records(&self) -> Vec<Delegation> {
        Vec::new()
    }
}

pub struct RealDelegate {
    records: PathBuf,
    folders: Folders,
    stop: Arc<AtomicBool>,
    quota: Arc<crate::delegate_quota_cli::SocketQuota>,
}

impl RealDelegate {
    pub fn new(layout: &Layout) -> RealDelegate {
        let real_home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
        let path = std::env::var("PATH").unwrap_or_default();
        let folders = crate::delegate_cli::folders(
            layout,
            &real_home,
            path,
            std::env::var_os("CODEX_HOME").as_deref(),
        );
        RealDelegate {
            records: layout.data_dir.join(record::FOLDER),
            quota: delegate_cli::quota_switch(layout, &folders),
            folders,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

pub fn cut(text: String) -> String {
    if text.len() <= OUTPUT_CAP {
        return text;
    }
    let mut end = OUTPUT_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[output cut at {} KB]\n",
        &text[..end],
        OUTPUT_CAP / 1024
    )
}

impl DelegateRunner for RealDelegate {
    fn records(&self) -> Vec<Delegation> {
        record::read_all(&self.records)
    }

    fn run(&self, args: &[String]) -> (i32, String, String) {
        let mut deps = real::deps(&self.folders, self.stop.clone());
        deps.quota_switch = Some(self.quota.clone());
        let ctx = Context {
            cwd: Path::new("/"),
            home: Some(&self.folders.home),
            depth: Some(NESTED_DEPTH),
            record: None,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = command::run(args, &ctx, deps, &mut out, &mut err);
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        (code, text(out), text(err))
    }
}

const CLAUDE_REMOTE: &str =
    "Claude jobs run on an account that notchling delegate claude picks, so a Claude follow-up can't go to another machine";

fn check_followup(args: &[String]) -> Result<Parsed, ApiError> {
    let scanned = followup::scan(args).map_err(bad)?;
    if scanned.file.is_some() {
        return Err(bad("--file isn't allowed for a job on another machine"));
    }
    if let Some(name) = scanned.tool {
        match Tool::from_name(name) {
            Some(Tool::Codex) => return Err(bad(CODEX_DELEGATE)),
            Some(Tool::Claude) => return Err(bad(CLAUDE_REMOTE)),
            Some(Tool::Agy) => {}
            None => {
                return Err(bad(format!(
                    "Unknown tool {name}. Use codex, agy or claude."
                )))
            }
        }
    }
    let mut pseudo = vec![Tool::Agy.raw().to_string()];
    pseudo.extend(scanned.passed);
    pseudo.push("--".to_string());
    pseudo.push(scanned.text);
    check(&pseudo)
}

pub fn resolve(args: &[String], records: &[Delegation]) -> Result<Vec<String>, ApiError> {
    if !followup::wants(args) {
        return Ok(args.to_vec());
    }
    check_followup(args)?;
    let resolved = followup::rewrite(args, records, &|_| None).map_err(bad)?;
    if resolved.first().and_then(|t| Tool::from_name(t)) == Some(Tool::Claude) {
        return Err(bad(CLAUDE_REMOTE));
    }
    Ok(resolved)
}

pub fn check(args: &[String]) -> Result<Parsed, ApiError> {
    if followup::wants(args) {
        return check_followup(args);
    }
    let head: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .take_while(|a| *a != "--")
        .collect();
    for flag in ["--write", "--prompt-file", "--out"] {
        if head.contains(&flag) {
            return Err(bad(format!(
                "{flag} isn't allowed for a job on another machine"
            )));
        }
    }
    let parsed = options::parse(args, Path::new("/"), None).map_err(|e| bad(e.message))?;
    if parsed.options.tool == Tool::Codex {
        return Err(bad(CODEX_DELEGATE));
    }
    if !head.contains(&"--folder") {
        return Err(bad("--folder is needed for a job on another machine"));
    }
    if parsed.options.timeout > Duration::from_secs(MAX_REMOTE_TIMEOUT_SECS) {
        return Err(bad(format!(
            "--timeout is at most {MAX_REMOTE_TIMEOUT_SECS} seconds for a job on another machine"
        )));
    }
    Ok(parsed)
}

pub fn args_of(value: &Value) -> Result<Vec<String>, ApiError> {
    value
        .as_array()
        .and_then(|list| {
            list.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
        })
        .ok_or_else(|| bad("args is a list of strings"))
}

pub type Call<'a> = dyn FnMut(&str, Value) -> Result<Value, ClientError> + 'a;

fn find_node(status: &Value, wanted: &str) -> Option<String> {
    let members = status.get("members").and_then(Value::as_array)?;
    let lower = wanted.to_lowercase();
    members
        .iter()
        .filter(|m| m.get("state").and_then(Value::as_str) == Some("active"))
        .find(|m| {
            m.get("id").and_then(Value::as_str) == Some(wanted)
                || m.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.to_lowercase() == lower)
        })
        .and_then(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
}

fn followup_list(rest: &[String], cwd: &Path, home: Option<&Path>) -> Result<Vec<String>, String> {
    let scanned = followup::scan(rest)?;
    let mut list = vec!["followup".to_string(), scanned.job.to_string()];
    if let Some(tool) = scanned.tool {
        list.extend(["--tool".to_string(), tool.to_string()]);
    }
    let mut passed = scanned.passed.iter();
    while let Some(flag) = passed.next() {
        list.push(flag.clone());
        if matches!(flag.as_str(), "--write" | "--map" | "--json") {
            continue;
        }
        if let Some(value) = passed.next() {
            let value = if flag == "--folder" {
                options::absolute(value, cwd, home)
            } else {
                value.clone()
            };
            list.push(value);
        }
    }
    let mut prompt = scanned.text.clone();
    if let Some(path) = scanned.file {
        let log = std::fs::read_to_string(path).map_err(|_| format!("Couldn't read {path}."))?;
        prompt = followup::with_log(prompt, &log);
    }
    list.push("--".to_string());
    list.push(prompt);
    Ok(list)
}

pub struct Recording {
    pub dir: PathBuf,
    pub parent: String,
    pub parent_cwd: String,
    pub pid: u32,
}

pub fn run_remote(
    machine: &str,
    rest: &[String],
    places: (&Path, Option<&Path>),
    call: &mut Call<'_>,
    io: (&mut dyn Write, &mut dyn Write),
) -> i32 {
    run_recorded(machine, rest, places, call, io, None)
}

fn settle(started: Option<&(Recorder, Tool)>, exit: Option<i32>, out: &str) {
    let Some((recorder, tool)) = started else {
        return;
    };
    let mut outcome = Outcome::new(*tool);
    let Some(exit) = exit else {
        recorder.finish(&outcome, true, now_secs());
        return;
    };
    let reported = serde_json::from_str::<Value>(out.trim()).unwrap_or(Value::Null);
    let field = |name: &str| reported.get(name).and_then(Value::as_str);
    recorder.learned(field("account"), field("model"), field("effort"));
    if exit != contract::OK {
        outcome.error = Some(String::new());
    }
    recorder.finish(&outcome, false, now_secs());
}

pub fn run_recorded(
    machine: &str,
    rest: &[String],
    (cwd, home): (&Path, Option<&Path>),
    call: &mut Call<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
    recording: Option<&Recording>,
) -> i32 {
    let json = contract::wants_json(rest);
    let list = if followup::wants(rest) {
        match followup_list(rest, cwd, home) {
            Ok(list) => list,
            Err(message) => return Failure::usage(message).emit(json, out, err),
        }
    } else {
        match options::parse(rest, cwd, home) {
            Ok(parsed) => to_args(&parsed),
            Err(e) => return Failure::usage(e.message).emit(json, out, err),
        }
    };
    if let Err(e) = check(&list) {
        return Failure::usage(e.message).emit(json, out, err);
    }
    let status = match call(ops::CLUSTER_STATUS, json!({})) {
        Ok(status) => status,
        Err(e) => return Failure::from_client(Some(ops::CLUSTER_STATUS), e).emit(json, out, err),
    };
    let Some(node) = find_node(&status, machine) else {
        return Failure::new(
            contract::BAD_REQUEST,
            "bad_value",
            "No active machine has that name.",
        )
        .with_human(format!("No node named {machine}."))
        .with_op(ops::CLUSTER_DISPATCH)
        .emit(json, out, err);
    };
    let key = notchling_engine::vault::random_id("d-").unwrap_or_else(|| {
        format!(
            "d-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        )
    });
    let machine_name = reply_machine(&status, &node, machine);
    let plain = recording.is_some() && !json && !followup::wants(rest);
    let mut list = list;
    if plain {
        let at = list.len().saturating_sub(2);
        list.insert(at, "--json".to_string());
    }
    let started = recording.and_then(|at| {
        let record = remote_record(
            &machine_name,
            &key,
            rest,
            (&at.parent, &at.parent_cwd),
            (cwd, home),
            (now_secs(), at.pid),
        )?;
        let tool = Tool::from_name(&record.tool)?;
        Some((Recorder::start(&at.dir, record, now_secs()), tool))
    });
    let reply = match call(
        ops::CLUSTER_DISPATCH,
        json!({"node": node, "delegate": list, "key": key}),
    ) {
        Ok(reply) => reply,
        Err(e) => {
            settle(started.as_ref(), None, "");
            return Failure::from_client(Some(ops::CLUSTER_DISPATCH), e).emit(json, out, err);
        }
    };
    if let (Some(warning), false) = (reply.get("warning").and_then(Value::as_str), json) {
        let _ = writeln!(err, "{warning}");
    }
    let Some(code) = reply.get("exit").and_then(Value::as_i64) else {
        settle(started.as_ref(), None, "");
        let job = reply.get("job").and_then(Value::as_str).unwrap_or("");
        let state = reply.get("state").and_then(Value::as_str).unwrap_or("");
        return Failure::failed("The job has not finished.")
            .with_human(format!("The job {job} is {state}."))
            .with_op(ops::CLUSTER_DISPATCH)
            .emit(json, out, err);
    };
    let text = |name: &str| reply.get(name).and_then(Value::as_str).unwrap_or("");
    settle(
        started.as_ref(),
        Some(i32::try_from(code).unwrap_or(contract::FAILED)),
        text("out"),
    );
    let shown = if plain {
        notchling_engine::delegate::outcome::plain_from_json(text("out"))
            .or_else(|| error_message(text("out")))
    } else {
        None
    };
    let tagged = tag_machine(shown.as_deref().unwrap_or(text("out")), &machine_name, json);
    delegate_cli::conclude(
        i32::try_from(code).unwrap_or(contract::FAILED),
        (&tagged, text("err")),
        json,
        (out, err),
    )
}

fn reply_machine(status: &Value, node: &str, typed: &str) -> String {
    status
        .get("members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|m| m.get("id").and_then(Value::as_str) == Some(node))
        .and_then(|m| m.get("name").and_then(Value::as_str))
        .filter(|n| !n.is_empty())
        .unwrap_or(typed)
        .to_owned()
}

pub fn tag_machine(out: &str, machine: &str, json: bool) -> String {
    if !json {
        return out.to_owned();
    }
    match serde_json::from_str::<Value>(out.trim()) {
        Ok(Value::Object(mut object)) if !object.get("error").is_some_and(Value::is_object) => {
            object.insert("machine".into(), Value::String(machine.to_owned()));
            format!("{}\n", Value::Object(object))
        }
        _ => out.to_owned(),
    }
}

pub fn remote_record(
    machine: &str,
    key: &str,
    args: &[String],
    (parent, parent_cwd): (&str, &str),
    (cwd, home): (&Path, Option<&Path>),
    (now, pid): (f64, u32),
) -> Option<Delegation> {
    if followup::wants(args) {
        return None;
    }
    let parsed = options::parse(args, cwd, home).ok()?;
    let mut record = Delegation::new(parent, parent_cwd, &parsed.options, now, pid);
    record.machine = Some(machine.to_owned());
    record.dispatch = Some(key.to_owned());
    Some(record)
}

fn error_message(out: &str) -> Option<String> {
    let value = serde_json::from_str::<Value>(out.trim()).ok()?;
    let message = value.get("error")?.get("message")?.as_str()?;
    Some(format!("{message}\n"))
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn run_machine(args: &[String]) -> Option<i32> {
    let json = contract::wants_json(args);
    let (machine, rest) = match take_machine(args) {
        Ok(taken) => taken,
        Err(e) => return Some(Failure::usage(e.message).report(json)),
    };
    let machine = machine?;
    let Some(layout) = Layout::from_env(None) else {
        return Some(Failure::not_running().report(json));
    };
    let Ok(cwd) = std::env::current_dir() else {
        return Some(Failure::failed("Can't tell which folder this runs in.").report(json));
    };
    let home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
    let mut client =
        match Client::connect(&layout.socket, ClientKind::Cli, env!("CARGO_PKG_VERSION")) {
            Ok(client) => client,
            Err(e) => return Some(Failure::from_client(None, e).report(json)),
        };
    client.set_timeout(DELEGATE_WAIT + Duration::from_secs(60));
    let mut call = |op: &str, args: Value| client.call(op, args);
    let recording = std::env::var(record::PARENT_VARIABLE)
        .ok()
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .map(|parent| Recording {
            dir: layout.data_dir.join(record::FOLDER),
            parent,
            parent_cwd: cwd.to_string_lossy().into_owned(),
            pid: std::process::id(),
        });
    let code = run_recorded(
        &machine,
        &rest,
        (&cwd, Some(&home)),
        &mut call,
        (&mut std::io::stdout(), &mut std::io::stderr()),
        recording.as_ref(),
    );
    Some(code)
}

#[cfg(test)]
#[path = "cluster_dispatch_delegate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cluster_dispatch_machine_tests.rs"]
mod machine_tests;
