use crate::acting_ops::bad;
use crate::cluster_node::DELEGATE_WAIT;
use crate::contract::{self, Failure};
use crate::delegate_claude_cli::{is_auto, retry_args};
use crate::delegate_claude_failover::{follow, NoSeat, Seats};
use crate::delegate_claude_seat::{claim, Ask, ClaudeCall, Seat, Unseated};
use crate::delegate_cli;
use crate::layout::Layout;
use notchling_cluster::shell_job::CODEX_DELEGATE;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::{ClaudeTarget, Deps};
use notchling_engine::delegate::followup;
use notchling_engine::delegate::options::{
    self, take_machine, to_args, Parsed, Tool, MAX_REMOTE_TIMEOUT_SECS,
};
use notchling_engine::delegate::outcome::{render, to_json, Outcome, NO_ACCOUNT, NO_ROOM};
use notchling_engine::delegate::real;
use notchling_engine::delegate::record::{self, Delegation, Recorder};
use notchling_engine::delegate::record_cache;
use notchling_engine::delegate::role_models::Asked;
use notchling_engine::delegate::target::claims_account;
use notchling_local_api::{ops, ApiError, Client, ClientError, ClientKind};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const OUTPUT_CAP: usize = 256 * 1024;
const NESTED_DEPTH: &str = "1";

pub trait DelegateRunner: Send + Sync {
    fn run(&self, args: &[String]) -> (i32, String, String);

    fn run_stoppable(&self, args: &[String], _stop: Arc<AtomicBool>) -> (i32, String, String) {
        self.run(args)
    }

    fn records(&self) -> Arc<Vec<Delegation>> {
        Arc::default()
    }

    fn stopped(&self) -> bool {
        false
    }
}

pub type MakeDeps = Arc<dyn Fn(Arc<AtomicBool>) -> Deps + Send + Sync>;

pub struct RealDelegate {
    records: PathBuf,
    home: PathBuf,
    make: MakeDeps,
    stop: Arc<AtomicBool>,
    claude: Option<ClaudeCall>,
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
        let quota = delegate_cli::quota_switch(layout, &folders);
        let home = folders.home.clone();
        let make: MakeDeps = Arc::new(move |stop| {
            let mut deps = real::deps(&folders, stop);
            deps.quota_switch = Some(quota.clone());
            deps.pool = Some(quota.clone());
            deps
        });
        RealDelegate::with_deps(layout.data_dir.join(record::FOLDER), home, make)
    }

    pub fn with_deps(records: PathBuf, home: PathBuf, make: MakeDeps) -> RealDelegate {
        RealDelegate {
            records,
            home,
            make,
            stop: Arc::new(AtomicBool::new(false)),
            claude: None,
        }
    }

    pub fn with_account(mut self, claude: ClaudeCall) -> RealDelegate {
        self.claude = Some(claude);
        self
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
    fn records(&self) -> Arc<Vec<Delegation>> {
        record_cache::read_now(&self.records).list
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.run_with_stop(args, self.stop.clone())
    }

    fn run_stoppable(&self, args: &[String], stop: Arc<AtomicBool>) -> (i32, String, String) {
        let combined = Arc::new(AtomicBool::new(
            self.stop.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst),
        ));
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let daemon_stop = self.stop.clone();
        let merged = combined.clone();
        std::thread::spawn(move || loop {
            if daemon_stop.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) {
                merged.store(true, Ordering::SeqCst);
                return;
            }
            if !matches!(
                done_rx.recv_timeout(Duration::from_millis(50)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return;
            }
        });
        let result = self.run_with_stop(args, combined);
        drop(done_tx);
        result
    }
}

fn at_a_limit(said: (i32, String, String), ran_on: &[String]) -> (i32, String, String) {
    let (code, out, err) = said;
    let out = match serde_json::from_str::<Value>(&out) {
        Ok(Value::Object(mut outcome)) => {
            outcome.insert("code".to_string(), json!(NO_ROOM));
            outcome.insert("attemptAccounts".to_string(), json!(ran_on));
            format!("{}\n", Value::Object(outcome))
        }
        _ => out,
    };
    (code, out, err)
}

fn unseated(job: &Parsed, unseated: Unseated, ran_on: Vec<String>) -> (i32, String, String) {
    let (code, why) = match unseated {
        Unseated::Limit { why, .. } => (NO_ROOM, why),
        Unseated::Refused(why) => (NO_ACCOUNT, why),
    };
    let why = crate::search_redact::mask(&why);
    let mut outcome = Outcome::new(job.options.tool);
    outcome.model.clone_from(&job.options.model);
    outcome.effort.clone_from(&job.options.effort);
    outcome.reason.clone_from(&job.reason);
    outcome.code = Some(code.into());
    outcome.attempt_accounts = ran_on;
    outcome.error = Some(why.clone());
    let said = match job.json {
        true => to_json(&outcome),
        false => render(&outcome),
    };
    (outcome.exit_code(), format!("{said}\n"), format!("{why}\n"))
}

impl RealDelegate {
    fn seated(&self, args: &[String]) -> Option<(&ClaudeCall, Parsed)> {
        let call = self.claude.as_ref()?;
        let job = options::parse(args, Path::new("/"), Some(&self.home)).ok()?;
        let ready = claims_account(job.options.tool.raw())
            && is_auto(job.account.as_deref())
            && Path::new(&job.options.folder).exists();
        ready.then_some((call, job))
    }

    fn run_once(&self, args: &[String], deps: Deps) -> (i32, String, String) {
        let ctx = Context {
            cwd: Path::new("/"),
            home: Some(&self.home),
            depth: Some(NESTED_DEPTH),
            record: None,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = command::run(args, &ctx, deps, &mut out, &mut err);
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        (code, text(out), text(err))
    }

    fn run_with_stop(&self, args: &[String], stop: Arc<AtomicBool>) -> (i32, String, String) {
        if self.stopped() {
            let why = notchling_locale::delegate::quitting();
            return (contract::BUSY, String::new(), format!("{why}\n"));
        }
        let mut deps = (self.make)(stop.clone());
        let Some((call, job)) = self.seated(args) else {
            return self.run_once(args, deps);
        };
        let started_at = Instant::now();
        let told = match deps.new_choice {
            true => Asked::of(&job),
            false => Asked::default(),
        };
        let ask = Ask {
            model: job.options.model.as_deref(),
            bot: false,
            write: job.options.write,
            told: &told,
        };
        let seat = match claim(call, &mut deps, job.options.timeout, ask) {
            Ok(seat) => seat,
            Err(refused) => return unseated(&job, refused, Vec::new()),
        };
        let said = self.run_once(args, deps);
        let first = said.0;
        let mut seats = JobSeats {
            real: self,
            call,
            base: to_args(&job),
            job: &job,
            told: &told,
            stop,
            seat: Some(seat),
            next: None,
            said,
            limited: false,
            ran_on: Vec::new(),
        };
        let left = || job.options.timeout.saturating_sub(started_at.elapsed());
        let followed = follow(&mut seats, first, &left);
        let _ = seats.at_limit();
        match followed {
            Ok(_) if seats.limited => at_a_limit(seats.said, &seats.ran_on),
            Ok(_) => seats.said,
            Err(full) => unseated(&job, full, seats.ran_on),
        }
    }
}

struct JobSeats<'a> {
    real: &'a RealDelegate,
    call: &'a ClaudeCall,
    base: Vec<String>,
    job: &'a Parsed,
    told: &'a Asked,
    stop: Arc<AtomicBool>,
    seat: Option<Seat>,
    next: Option<(Seat, Deps)>,
    said: (i32, String, String),
    limited: bool,
    ran_on: Vec<String>,
}

impl Seats for JobSeats<'_> {
    type Full = Unseated;

    fn at_limit(&mut self) -> Option<ClaudeTarget> {
        let seat = self.seat.take()?;
        self.limited = seat.at_limit();
        self.ran_on.push(seat.target().account.clone());
        let go_on = self.limited && !self.stop.load(Ordering::SeqCst);
        go_on.then(|| seat.target().clone())
    }

    fn claim(&mut self, left: Duration) -> Result<ClaudeTarget, NoSeat<Unseated>> {
        let mut deps = (self.real.make)(self.stop.clone());
        deps.pool = None;
        let ask = Ask {
            model: self.job.options.model.as_deref(),
            bot: false,
            write: self.job.options.write,
            told: self.told,
        };
        let seat = claim(self.call, &mut deps, left, ask).map_err(|refused| match refused {
            Unseated::Limit { .. } => NoSeat::Full(refused),
            Unseated::Refused(_) => NoSeat::Other,
        })?;
        let target = seat.target().clone();
        self.next = Some((seat, deps));
        Ok(target)
    }

    fn give_back(&mut self, _unused: ClaudeTarget) {
        self.next = None;
    }

    fn run(&mut self, _from: &ClaudeTarget, _to: ClaudeTarget, left: Duration) -> i32 {
        if let Some((seat, deps)) = self.next.take() {
            self.said = self.real.run_once(&retry_args(&self.base, left), deps);
            self.seat = Some(seat);
        }
        self.said.0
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
    let shown = if plain { plain_view(text("out")) } else { None };
    let (shown_out, shown_err) = shown.unwrap_or_else(|| (text("out").to_owned(), String::new()));
    let tagged = tag_machine(&shown_out, &machine_name, json);
    let tagged_err = format!("{shown_err}{}", text("err"));
    delegate_cli::conclude(
        i32::try_from(code).unwrap_or(contract::FAILED),
        (&tagged, &tagged_err),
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

const CUT_MARK: &str = "[output cut at";

fn cut_reply(out: &str) -> Option<String> {
    let marker = out.lines().rev().find(|l| l.starts_with(CUT_MARK))?;
    let start = out.find("\"reply\":\"")? + "\"reply\":\"".len();
    let mut reply = String::new();
    let mut chars = out[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => reply.push('\n'),
                Some('t') => reply.push('\t'),
                Some('r') => {}
                Some('u') => {
                    let code: String = chars.by_ref().take(4).collect();
                    let decoded = u32::from_str_radix(&code, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or('\u{fffd}');
                    reply.push(decoded);
                }
                Some(other) => reply.push(other),
                None => break,
            },
            '\n' => break,
            other => reply.push(other),
        }
    }
    let reply = reply.trim_end_matches(['\n', '\\']).to_owned();
    Some(format!("{reply}\n{marker}\n"))
}

fn plain_view(out: &str) -> Option<(String, String)> {
    if let Some(text) = notchling_engine::delegate::outcome::plain_from_json(out) {
        return Some((text, String::new()));
    }
    let value = serde_json::from_str::<Value>(out.trim()).ok();
    if let Some(message) = value
        .as_ref()
        .and_then(|v| v.get("error")?.get("message")?.as_str())
    {
        return Some((String::new(), format!("{message}\n")));
    }
    if value.is_none() {
        return cut_reply(out).map(|text| (text, String::new()));
    }
    None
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
    let codex_home = layout.codex_dir();
    let agy_root = layout.antigravity_dir();
    let agent_home = layout.agent_dir();
    let claude_roots = layout.roots();
    let recording = crate::caller_session::delegate_parent(&crate::caller_session::CallerRoots {
        claude: &claude_roots,
        codex_home: Some(&codex_home),
        agy_root: Some(&agy_root),
        agent_home: Some(&agent_home),
    })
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
#[path = "dispatch_delegate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dispatch_machine_tests.rs"]
mod machine_tests;
