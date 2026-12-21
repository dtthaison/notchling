use super::agy_ask;
use super::agy_confine;
use super::agy_evidence::ToolEvidence;
use super::agy_pick;
use super::deps::Deps;
use super::handoff;
use super::media;
use super::options::{deadline_ms, Options, Tool};
use super::outcome::Outcome;
use super::progress::{self, Waited};
use crate::ask::DEADLINE_VARIABLE;
use crate::tools::acp::{Connection, Handler, METHOD_NOT_FOUND};
use crate::tools::agy::runner::NO_BINARY;
use crate::tools::agy::{ConfigOption, ConfigValue};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const TICK: Duration = Duration::from_millis(50);
pub const TOOLS_OFF_ERROR: &str = "Antigravity used a tool while tools were off.";
const FOLLOW_UPS: usize = 2;
const AUTO_MODE: &str = "auto";

#[derive(Default)]
struct State {
    loading: bool,
    session: Option<String>,
    segment: String,
    last_segment: String,
    declined: Vec<String>,
    exited: Option<String>,
    tool_used: bool,
    tools: ToolEvidence,
}

impl State {
    fn close_segment(&mut self) {
        let text = self.segment.trim();
        if !text.is_empty() {
            self.last_segment = text.to_string();
        }
        self.segment.clear();
    }

    fn permission_evidence(&mut self, session_id: Option<&str>) -> Option<&mut ToolEvidence> {
        let session = self.session.as_deref()?;
        if self.loading || session_id.is_some_and(|id| id != session) {
            return None;
        }
        if session_id.is_none() {
            self.tools.unreadable();
        }
        Some(&mut self.tools)
    }
}

struct Listener {
    write: bool,
    tools_off: bool,
    confine: Option<PathBuf>,
    root: PathBuf,
    auto: AtomicBool,
    notchling: PathBuf,
    commands: Vec<String>,
    state: Mutex<State>,
    conn: OnceLock<Connection>,
}

impl Listener {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn permission(&self, id: &Value, params: &Value) {
        let Some(conn) = self.conn.get() else {
            return;
        };
        let session_id = params.get("sessionId").and_then(Value::as_str);
        let call = params.get("toolCall").unwrap_or(&Value::Null);
        let kind = call.get("kind").and_then(Value::as_str).unwrap_or("");
        let options: &[Value] = params
            .get("options")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        let option = |prefix: &str| -> Option<String> {
            let kind_of = |o: &Value| {
                o.get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            let id_of = |o: &Value| o.get("optionId").and_then(Value::as_str).map(String::from);
            options
                .iter()
                .find(|o| kind_of(o) == format!("{prefix}_once"))
                .and_then(id_of)
                .or_else(|| {
                    options
                        .iter()
                        .find(|o| kind_of(o).starts_with(prefix))
                        .and_then(id_of)
                })
        };
        if !self.tools_off
            && self.confine.is_none()
            && kind == "execute"
            && (agy_ask::allows(&json!({"params": params}), &self.notchling)
                || agy_ask::runs_listed(&json!({"params": params}), &self.commands, &self.root))
        {
            let once = options
                .iter()
                .find(|o| o.get("kind").and_then(Value::as_str) == Some("allow_once"))
                .and_then(|o| o.get("optionId").and_then(Value::as_str));
            if let Some(allow) = once {
                if let Some(evidence) = self.lock().permission_evidence(session_id) {
                    evidence.allowed(call);
                }
                conn.respond(id, selected(allow));
                return;
            }
        }
        let in_bounds = match &self.confine {
            Some(root) => agy_confine::allows(root, kind, call),
            None if self.auto.load(Ordering::SeqCst) => agy_confine::within(&self.root, call),
            None => true,
        };
        if self.write && in_bounds && ["edit", "delete", "move"].contains(&kind) {
            if let Some(allow) = option("allow") {
                if let Some(evidence) = self.lock().permission_evidence(session_id) {
                    evidence.allowed(call);
                }
                conn.respond(id, selected(&allow));
                return;
            }
        }
        let title = call
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(kind)
            .to_string();
        let mut state = self.lock();
        state.declined.push(title);
        if let Some(evidence) = state.permission_evidence(session_id) {
            evidence.declined(call, kind == "execute");
        }
        drop(state);
        match option("reject") {
            Some(reject) => conn.respond(id, selected(&reject)),
            None => conn.respond(id, json!({"outcome": {"outcome": "cancelled"}})),
        }
    }
}

fn selected(option: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option}})
}

impl Handler for Listener {
    fn notification(&self, method: &str, params: &Value) {
        if method != "session/update" {
            return;
        }
        let mut state = self.lock();
        if state.loading {
            return;
        }
        let update = params.get("update").unwrap_or(&Value::Null);
        match update.get("sessionUpdate").and_then(Value::as_str) {
            Some("agent_message_chunk") => {
                if let Some(text) = update
                    .get("content")
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str)
                {
                    state.segment.push_str(text);
                }
            }
            Some("tool_call" | "tool_call_update") if self.tools_off => state.tool_used = true,
            Some(kind @ ("tool_call" | "tool_call_update")) => {
                let new_call = kind == "tool_call";
                match params.get("sessionId").and_then(Value::as_str) {
                    Some(id) if state.session.as_deref() == Some(id) => {
                        state.tools.update(update, new_call);
                    }
                    None => state.tools.unreadable(),
                    Some(_) => {}
                }
                if new_call {
                    state.close_segment();
                }
            }
            None => state.tools.unreadable(),
            _ => {}
        }
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        if method == "session/request_permission" {
            self.permission(id, params);
        } else if let Some(conn) = self.conn.get() {
            conn.respond_error(id, METHOD_NOT_FOUND, "Not offered in a delegated run.");
        }
    }

    fn exit(&self, message: Option<String>) {
        self.lock().exited = Some(message.unwrap_or_else(|| "Antigravity stopped.".into()));
    }

    fn unreadable_message(&self) {
        let mut state = self.lock();
        if !state.loading {
            state.tools.unreadable();
        }
    }
}

enum Stop {
    Error(String),
    ToolUsed,
    Timeout,
    Signal,
}

struct Control<'a> {
    deadline: Instant,
    deps: &'a Deps,
}

impl Control<'_> {
    fn cut(&self) -> Option<Stop> {
        if Instant::now() >= self.deadline {
            Some(Stop::Timeout)
        } else if self.deps.stop.load(Ordering::SeqCst) {
            Some(Stop::Signal)
        } else {
            None
        }
    }
}

struct Run<'a> {
    listener: Arc<Listener>,
    conn: Connection,
    ctl: Control<'a>,
}

impl Run<'_> {
    fn call(&self, method: &str, params: Value, ends_load: bool) -> Result<Value, Stop> {
        let (tx, rx) = channel();
        let listener = self.listener.clone();
        self.conn.request(
            method,
            params,
            Box::new(move |result| {
                if ends_load {
                    listener.lock().loading = false;
                }
                let _ = tx.send(result);
            }),
        );
        loop {
            let received = rx.recv_timeout(TICK);
            if self.listener.lock().tool_used {
                return Err(Stop::ToolUsed);
            }
            match received {
                Ok(Ok(result)) => return Ok(result),
                Ok(Err(e)) => return Err(Stop::Error(e)),
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(stop) = self.ctl.cut() {
                        return Err(stop);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Stop::Error("Antigravity stopped.".into()))
                }
            }
        }
    }
}

pub const ARGS: [&str; 1] = ["acp"];

pub fn child_env(options: &Options, deps: &Deps) -> Vec<(String, String)> {
    let mut env = vec![(
        DEADLINE_VARIABLE.to_string(),
        deadline_ms(options.timeout).to_string(),
    )];
    if options.write && !deps.tools_off {
        if !deps.confine {
            env.extend(agy_confine::sandbox_env(
                std::env::var_os("PATH").as_deref(),
                std::env::var_os("HOME").map(PathBuf::from).as_deref(),
            ));
        }
        env.push((
            super::claude_run::CARGO_TARGET_DIR.to_string(),
            super::build_target::dir_for(&options.folder).unwrap_or_default(),
        ));
        env.push((
            super::claude_run::CARGO_INCREMENTAL.to_string(),
            "0".to_string(),
        ));
    }
    if let Some(home) = &deps.agy_home {
        env.extend(agy_confine::real_home_env(
            std::env::var_os("HOME").map(PathBuf::from).as_deref(),
            home,
            &|key| std::env::var_os(key).is_some(),
        ));
        if let Some(root) = home.parent() {
            env.extend(crate::accounts::antigravity::scoped_home::delegate_env(
                root,
            ));
            env.push((
                "TMPDIR".into(),
                root.join("tmp").to_string_lossy().into_owned(),
            ));
        }
        env.push(("HOME".to_string(), home.to_string_lossy().into_owned()));
    }
    env
}

pub fn run(options: &Options, deps: &Deps, progress_out: &mut dyn Write) -> Outcome {
    let started = Instant::now();
    let since = SystemTime::now();
    let mut o = Outcome::new(Tool::Agy);
    let Some(binary) = &deps.agy_binary else {
        o.error = Some(NO_BINARY.into());
        return o;
    };
    let env = child_env(options, deps);
    let args: Vec<String> = ARGS.iter().map(|a| a.to_string()).collect();
    let spawned = match deps
        .agy
        .spawn_with_env(binary, &args, &options.folder, &env)
    {
        Ok(s) => s,
        Err(e) => {
            o.error = Some(e);
            return o;
        }
    };
    if let Some(home) = &deps.agy_home {
        let noted = spawned
            .process
            .pid()
            .and_then(|pid| crate::tools::codex::process::start_of(pid).map(|start| (pid, start)))
            .is_some_and(|(pid, start)| {
                crate::accounts::antigravity::scoped_home::note_child(home, pid, start).is_ok()
            });
        if !noted {
            spawned.process.killer().kill();
            o.error = Some(notchling_locale::delegate::agy_not_tracked().into());
            return o;
        }
    }
    o.session = options.session.clone();
    let listener = Arc::new(Listener {
        write: options.write && !deps.tools_off,
        tools_off: deps.tools_off,
        confine: deps.confine.then(|| agy_confine::root_of(&options.folder)),
        root: agy_confine::root_of(&options.folder),
        auto: AtomicBool::new(false),
        notchling: deps.notchling_binary.clone(),
        commands: if options.write && !deps.tools_off {
            options.commands.clone()
        } else {
            Vec::new()
        },
        state: Mutex::new(State::default()),
        conn: OnceLock::new(),
    });
    let conn = Connection::new(spawned, "Antigravity");
    let _ = listener.conn.set(conn.clone());
    conn.start(listener.clone());
    let run = Run {
        listener: listener.clone(),
        conn: conn.clone(),
        ctl: Control {
            deadline: Instant::now() + options.timeout,
            deps,
        },
    };

    let mut subagents: Vec<String> = Vec::new();
    let result = drive(
        &run,
        options,
        deps,
        &mut o,
        &mut subagents,
        since,
        progress_out,
    );
    if let Err(stop) = result {
        match stop {
            Stop::Error(e) => o.error = Some(e),
            Stop::ToolUsed => {
                o.error = Some(TOOLS_OFF_ERROR.into());
                notify_cancel(&run, &o);
                run.conn.close();
            }
            Stop::Timeout | Stop::Signal => {
                o.timed_out = matches!(stop, Stop::Timeout);
                o.error = Some("Stopped.".into());
                cancel(&run, &o, deps);
            }
        }
    }

    let mut state = listener.lock();
    state.close_segment();
    o.reply = if o.error.as_deref() == Some(TOOLS_OFF_ERROR) {
        String::new()
    } else {
        state.last_segment.clone()
    };
    o.declined = std::mem::take(&mut state.declined);
    if listener.write {
        o.agy_edit_evidence = state.tools.edit_evidence();
    }
    drop(state);
    if o.timed_out {
        o.error = Some(format!("Stopped after {} s.", options.timeout.as_secs()));
    }
    if let Some(session) = o.session.clone() {
        o.media = progress::media_sessions(&session, &subagents)
            .iter()
            .flat_map(|id| media::session_media(&deps.agy_media_root, id, since))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
    }
    o.seconds = started.elapsed().as_secs_f64();
    o.wrapped_up = handoff::wrapped_up(&o, options.timeout);
    if let Some(read) = &deps.agy_reading {
        let left = options.timeout.saturating_sub(started.elapsed());
        if !left.is_zero() && !o.timed_out && !deps.stop.load(Ordering::SeqCst) {
            read(left);
        }
    }
    conn.close();
    o
}

fn notify_cancel(run: &Run<'_>, o: &Outcome) {
    if let Some(session) = &o.session {
        run.conn
            .notify("session/cancel", json!({"sessionId": session}));
    }
}

fn cancel(run: &Run<'_>, o: &Outcome, deps: &Deps) {
    notify_cancel(run, o);
    let until = Instant::now() + deps.cancel_grace;
    while Instant::now() < until && run.listener.lock().exited.is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn drive(
    run: &Run<'_>,
    options: &Options,
    deps: &Deps,
    o: &mut Outcome,
    subagents: &mut Vec<String>,
    since: SystemTime,
    progress_out: &mut dyn Write,
) -> Result<(), Stop> {
    run.call(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "Notchling", "version": "1"},
        }),
        false,
    )?;

    let opened = match &options.session {
        Some(id) => {
            run.listener.lock().loading = true;
            run.call(
                "session/load",
                json!({"sessionId": id, "cwd": options.folder, "mcpServers": []}),
                true,
            )?
        }
        None => run.call(
            "session/new",
            json!({"cwd": options.folder, "mcpServers": []}),
            false,
        )?,
    };
    if let Some(id) = opened.get("sessionId").and_then(Value::as_str) {
        o.session = Some(id.to_string());
    }
    let session = o
        .session
        .clone()
        .ok_or_else(|| Stop::Error("Antigravity didn't open a session.".into()))?;
    run.listener.lock().session = Some(session.clone());
    if let Some(recorder) = &deps.recorder {
        recorder.session_known(&session, None, None);
    }

    let auto = configure(
        run,
        options,
        o,
        &session,
        &opened,
        &ConfigOption::parse(opened.get("configOptions")),
    )?;
    if let Some(recorder) = &deps.recorder {
        recorder.session_known(&session, o.model.as_deref(), o.effort.as_deref());
    }

    let rules = if auto {
        handoff::with_sandbox_rules(&options.prompt)
    } else if options.write && !deps.tools_off && !options.commands.is_empty() {
        format!(
            "{}\n\n{}",
            handoff::with_rules(&options.prompt, true, true),
            super::claude_run::footer(options)
        )
    } else {
        handoff::with_rules(&options.prompt, options.write, false)
    };
    let mut text = handoff::brief(&rules, options.timeout, SystemTime::now());
    let mut follow_ups = 0;
    loop {
        run.listener.lock().tools.begin_turn();
        let answer = run.call(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
            false,
        )?;
        let used = answer
            .get("usage")
            .and_then(|u| u.get("totalTokens"))
            .and_then(Value::as_u64);
        o.tokens = match (o.tokens, used) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        let reason = answer
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or("end_turn");
        if reason != "end_turn" {
            return Err(Stop::Error(format!("Antigravity stopped ({reason}).")));
        }
        if run.listener.tools_off
            || follow_ups >= FOLLOW_UPS
            || !run.listener.lock().tools.needs_follow_up()
        {
            break;
        }
        follow_ups += 1;
        run.listener.lock().close_segment();
        text = follow_up(options.write);
    }
    await_subagents(run, deps, &session, since, subagents, progress_out)
}

fn follow_up(write: bool) -> String {
    let said = if write {
        notchling_locale::delegate::shell_declined_write()
    } else {
        notchling_locale::delegate::shell_declined_read()
    };
    format!("{said} {}", notchling_locale::delegate::continue_task())
}

fn configure(
    run: &Run<'_>,
    options: &Options,
    o: &mut Outcome,
    session: &str,
    opened: &Value,
    config: &[ConfigOption],
) -> Result<bool, Stop> {
    let find = |id: &str| config.iter().find(|c| c.id == id);
    let models: Vec<String> = find("model")
        .map(|c| {
            c.values
                .iter()
                .map(|v: &ConfigValue| v.value.clone())
                .collect()
        })
        .unwrap_or_default();
    let (model, level) =
        agy_pick::pick(options.model.as_deref(), options.effort.as_deref(), &models);
    let mut steps: Vec<(&str, &str, String)> = Vec::new();
    if let Some(m) = &model {
        steps.push(("model", "--model", m.clone()));
    }
    if let Some(e) = &level {
        steps.push(("thought_level", "--effort", e.clone()));
    }
    let auto = options.write
        && !run.listener.tools_off
        && run.listener.confine.is_none()
        && mode_offered(opened, AUTO_MODE);
    if run.listener.confine.is_some() {
        steps.push(("mode", "--write", "default".into()));
    } else if options.write && !run.listener.tools_off && !auto {
        steps.push(("mode", "--write", "accept-edits".into()));
    }
    let refused = |config: &[ConfigOption], id: &str, flag: &str, value: &str| {
        let option = config.iter().find(|c| c.id == id)?;
        let offered = if id == "model" {
            agy_pick::accepted(value, None, &models)
        } else {
            option.values.iter().any(|v| v.value == value)
        };
        (!offered).then(|| {
            let choices: Vec<&str> = option.values.iter().map(|v| v.value.as_str()).collect();
            Stop::Error(format!(
                "{flag} {value} isn't offered. Choices: {}.",
                choices.join(", ")
            ))
        })
    };
    let moves_level = steps.iter().any(|(id, _, _)| *id == "model");
    for (id, flag, value) in &steps {
        let later = *id == "thought_level" && moves_level;
        if later && find(id).is_some_and(|o| !o.values.iter().any(|v| &v.value == value)) {
            continue;
        }
        if let Some(stop) = refused(config, id, flag, value) {
            return Err(stop);
        }
    }
    let current = |id: &str| {
        find(id)
            .map(|c| c.current.clone())
            .filter(|c| !c.is_empty())
    };
    o.model = model.or_else(|| current("model"));
    o.effort = level.or_else(|| current("thought_level"));
    let mut config = config.to_vec();
    for (id, flag, value) in steps {
        if id == "thought_level" {
            if let Some(stop) = refused(&config, id, flag, &value) {
                return Err(stop);
            }
        }
        let answer = run
            .call(
                "session/set_config_option",
                json!({"sessionId": session, "configId": id, "value": value}),
                false,
            )
            .map_err(|stop| match stop {
                Stop::Error(e) => Stop::Error(format!("Couldn't set {id}: {e}")),
                other => other,
            })?;
        if id == "model" {
            let fresh = ConfigOption::parse(answer.get("configOptions"));
            if !fresh.is_empty() {
                config = fresh;
            }
        }
    }
    if auto {
        run.call(
            "session/set_mode",
            json!({"sessionId": session, "modeId": AUTO_MODE}),
            false,
        )
        .map_err(|stop| match stop {
            Stop::Error(e) => Stop::Error(format!("Couldn't set mode: {e}")),
            other => other,
        })?;
        run.listener.auto.store(true, Ordering::SeqCst);
    }
    Ok(auto)
}

fn mode_offered(opened: &Value, mode: &str) -> bool {
    opened
        .get("modes")
        .and_then(|m| m.get("availableModes"))
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(mode))
        })
}

fn await_subagents(
    run: &Run<'_>,
    deps: &Deps,
    session: &str,
    since: SystemTime,
    subagents: &mut Vec<String>,
    progress_out: &mut dyn Write,
) -> Result<(), Stop> {
    let Some(folder) = media::session_folder(&deps.agy_media_root, session) else {
        return Ok(());
    };
    let system = folder.join(".system_generated");
    let stopped = || run.ctl.cut().is_some() || run.listener.lock().exited.is_some();
    let waited = progress::wait(&system, since, &stopped, &mut |n| {
        let _ = writeln!(progress_out, "Waiting for Antigravity's subagents ({n})…");
    });
    match waited {
        Waited::Done {
            text,
            subagents: ids,
        } => {
            *subagents = ids;
            if let Some(text) = text {
                let mut state = run.listener.lock();
                state.last_segment = text;
                state.segment.clear();
            }
            Ok(())
        }
        Waited::Stopped { subagents: ids } => {
            *subagents = ids;
            Err(run.ctl.cut().unwrap_or_else(|| {
                let tail = run.listener.lock().exited.clone();
                Stop::Error(tail.unwrap_or_else(|| "Antigravity stopped.".into()))
            }))
        }
        Waited::CannotWatch => Err(Stop::Error(format!(
            "Couldn't watch {} for the subagents' results.",
            system.display()
        ))),
    }
}

#[cfg(test)]
#[path = "agy_run_tests.rs"]
mod tests;
