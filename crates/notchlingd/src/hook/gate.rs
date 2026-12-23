use crate::checks_gate::GATE_WAIT;
use crate::hook::{
    ancestors, config_dir, headless, parent_pid_of_self, session_dirs, CONNECT_TIMEOUT, REPLY_SLACK,
};
use crate::hook_guard::{bounded, read_stdin, write_stdout};
use crate::hook_output::parse_event;
use crate::layout::Layout;
use notchling_engine::control::plan::CONFIG_DIR_VAR;
use notchling_engine::delegate::options::READ_ONLY_VARIABLE;
use notchling_local_api::{ops, Client, ClientKind, ConnectOptions};
use notchling_work::checks::gate::block_json;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const READ_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct GateOptions {
    pub socket: PathBuf,
    pub claude_dir: PathBuf,
    pub config_dir: Option<PathBuf>,
    pub ancestors: Vec<u32>,
    pub wait: Duration,
    pub slack: Duration,
    pub connect_timeout: Duration,
    pub check_server: bool,
    pub read_only: bool,
}

pub fn read_only_job(mark: Option<&str>) -> bool {
    mark == Some("1")
}

impl GateOptions {
    pub fn for_process(layout: &Layout) -> GateOptions {
        GateOptions {
            socket: layout.socket.clone(),
            claude_dir: layout.claude_dir.clone(),
            config_dir: config_dir(std::env::var_os(CONFIG_DIR_VAR)),
            ancestors: ancestors(parent_pid_of_self(), crate::hook::ANCESTORS),
            wait: GATE_WAIT,
            slack: REPLY_SLACK,
            connect_timeout: CONNECT_TIMEOUT,
            check_server: true,
            read_only: read_only_job(std::env::var(READ_ONLY_VARIABLE).ok().as_deref()),
        }
    }

    pub fn deadline(&self) -> Duration {
        self.wait + self.slack
    }
}

pub fn is_stop(event: &Value) -> bool {
    event.get("hook_event_name").and_then(Value::as_str) == Some("Stop")
}

pub fn ask(event: Value, options: &GateOptions) -> Option<Value> {
    if options.read_only
        || !is_stop(&event)
        || headless(
            &session_dirs(&options.claude_dir, options.config_dir.as_deref()),
            &options.ancestors,
        )
    {
        return None;
    }
    let connect = ConnectOptions {
        timeout: options.connect_timeout,
        check_server: options.check_server,
    };
    let mut client = Client::connect_with(
        &options.socket,
        ClientKind::Hook,
        env!("CARGO_PKG_VERSION"),
        &connect,
    )
    .ok()?;
    client.set_timeout(options.deadline());
    let reply = client
        .call(
            ops::CHECKS_GATE_REQUEST,
            json!({"event": event, "waitMs": options.wait.as_millis() as u64}),
        )
        .ok()?;
    let gate = reply.get("gate")?;
    if gate.get("verdict").and_then(Value::as_str) != Some("block") {
        return None;
    }
    let reason = gate
        .get("reason")
        .and_then(Value::as_str)
        .filter(|r| !r.trim().is_empty())?;
    Some(block_json(reason))
}

pub fn decide(input: &[u8], options: &GateOptions) -> Option<Value> {
    let event = parse_event(input)?;
    let options = options.clone();
    let limit = options.deadline();
    bounded(move || ask(event, &options), limit).flatten()
}

pub fn run_in(
    options: &GateOptions,
    read: impl FnOnce(Duration) -> Option<Vec<u8>>,
    emit: impl FnOnce(&[u8], Instant),
) -> i32 {
    let started = Instant::now();
    let deadline = started + options.deadline() + READ_LIMIT;
    let Some(input) = read(READ_LIMIT) else {
        return 0;
    };
    let Some(out) = decide(&input, options) else {
        return 0;
    };
    if let Ok(text) = serde_json::to_vec(&out) {
        if Instant::now() < deadline {
            emit(&text, deadline);
        }
    }
    0
}

pub fn run(layout: &Layout) -> i32 {
    run_in(&GateOptions::for_process(layout), read_stdin, write_stdout)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod hook_gate_tests;
