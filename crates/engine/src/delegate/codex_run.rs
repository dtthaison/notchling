use super::deps::Deps;
use super::handoff;
use super::media;
use super::options::{deadline_ms, Options, Tool, DEPTH_VARIABLE};
use super::outcome::Outcome;
use crate::ask::DEADLINE_VARIABLE;
use crate::tools::codex::plan::{
    arguments, valid_effort, valid_session_id, ExitInfo, Pick, TurnSpec, MAX_PROMPT_BYTES,
    WORKSPACE_WRITE,
};
use crate::tools::codex::process::{Next, Stream, ToolProcess};
use notchling_locale::delegate as words;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub const NO_BINARY: &str = "Couldn't find the codex command. Install the Codex CLI first.";
pub const HAS_SHELL: &str = "Codex always has a shell, so it can't run without tools.";
const READ_ONLY: &str = "read-only";
const TICK: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Seen {
    session: Option<String>,
    reply: String,
    tokens: Option<u64>,
    last_error: Option<String>,
}

fn read_event(line: &str, seen: &mut Seen, deps: &Deps, options: &Options) {
    let Ok(Value::Object(event)) = serde_json::from_str::<Value>(line.trim()) else {
        return;
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(String::from);
    let root = Value::Object(event);
    match text(&root, "type").as_deref() {
        Some("thread.started") => {
            if seen.session.is_none() {
                seen.session = text(&root, "thread_id");
                if let (Some(recorder), Some(session)) = (&deps.recorder, &seen.session) {
                    recorder.session_known(
                        session,
                        options.model.as_deref(),
                        options.effort.as_deref(),
                    );
                }
            }
        }
        Some("item.completed") => {
            if let Some(item) = root.get("item") {
                if text(item, "type").as_deref() == Some("agent_message") {
                    if let Some(t) = text(item, "text").filter(|t| !t.is_empty()) {
                        seen.reply = t;
                    }
                }
            }
        }
        Some("turn.completed") => {
            if let Some(u) = root.get("usage").filter(|u| u.is_object()) {
                let count = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
                seen.tokens = Some(count("input_tokens") + count("output_tokens"));
            }
        }
        Some("error" | "turn.failed") => {
            let message = text(&root, "message").or_else(|| {
                root.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .map(String::from)
            });
            if message.is_some() {
                seen.last_error = message;
            }
        }
        _ => {}
    }
}

enum Stage {
    Running,
    Interrupted(Instant),
    Terminated(Instant),
}

pub(super) fn watch(
    process: Arc<dyn ToolProcess>,
    deps: &Deps,
    timeout: Duration,
    timed_out: Arc<AtomicBool>,
    finished: std::sync::mpsc::Receiver<()>,
) {
    let deadline = Instant::now() + timeout;
    let mut stage = Stage::Running;
    loop {
        match finished.recv_timeout(TICK) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
        let now = Instant::now();
        stage = match stage {
            Stage::Running => {
                let due = now >= deadline;
                if due || deps.stop.load(Ordering::SeqCst) {
                    if due {
                        timed_out.store(true, Ordering::SeqCst);
                    }
                    process.interrupt();
                    Stage::Interrupted(now)
                } else {
                    Stage::Running
                }
            }
            Stage::Interrupted(at) if now.duration_since(at) >= deps.terminate_after => {
                process.terminate();
                Stage::Terminated(now)
            }
            Stage::Terminated(at) if now.duration_since(at) >= deps.terminate_after => {
                process.kill();
                return;
            }
            other => other,
        };
    }
}

pub fn spec(
    options: &Options,
    deps: &Deps,
    codex: &std::path::Path,
    home: &std::path::Path,
) -> TurnSpec {
    let pick = Pick {
        model: options.model.clone(),
        effort: options.effort.clone(),
    };
    let sandbox = if options.write {
        WORKSPACE_WRITE
    } else {
        READ_ONLY
    };
    let mut spec = TurnSpec {
        program: codex.to_path_buf(),
        args: arguments(
            &options.prompt,
            options.session.as_deref(),
            &options.folder,
            &pick,
            sandbox,
            options.write && deps.network,
        ),
        cwd: options.folder.clone(),
        env: vec![
            ("NO_COLOR".into(), None),
            ("PATH".into(), Some(deps.path.clone())),
            (DEPTH_VARIABLE.into(), Some(deps.depth.to_string())),
            (
                DEADLINE_VARIABLE.into(),
                Some(deadline_ms(options.timeout).to_string()),
            ),
            (
                "CODEX_HOME".into(),
                Some(home.to_string_lossy().into_owned()),
            ),
        ],
        own_group: false,
        stdin: None,
        keep_fd: None,
    };
    if options.write {
        spec.env.push((
            super::claude_run::CARGO_TARGET_DIR.into(),
            super::build_target::dir_for(&options.folder),
        ));
        spec.env.push((
            super::claude_run::CARGO_INCREMENTAL.into(),
            Some("0".into()),
        ));
    }
    spec
}

pub fn reply_of(output: &str, deps: &Deps, options: &Options) -> super::target::Reply {
    let mut seen = Seen::default();
    for line in output.lines() {
        read_event(line, &mut seen, deps, options);
    }
    super::target::Reply {
        session: seen.session,
        text: seen.reply,
        tokens: seen.tokens,
        cost_usd: None,
        error: seen.last_error,
        denied: Vec::new(),
    }
}

pub fn run(options: &Options, deps: &Deps) -> Outcome {
    run_in(options, deps, None)
}

pub(super) fn run_in(
    options: &Options,
    deps: &Deps,
    private: Option<(&std::path::Path, &std::fs::File)>,
) -> Outcome {
    let (private, seat) = (private.map(|p| p.0), private.map(|p| p.1));
    let started = Instant::now();
    let since = SystemTime::now();
    let mut o = Outcome::new(Tool::Codex);
    o.session = options.session.clone();
    o.model = options.model.clone();
    o.effort = options.effort.clone();
    if deps.tools_off {
        o.error = Some(HAS_SHELL.into());
        return o;
    }
    let Some(codex) = &deps.codex_binary else {
        o.error = Some(NO_BINARY.into());
        return o;
    };
    if let Some(effort) = options.effort.as_deref().filter(|e| !valid_effort(e)) {
        o.error = Some(format!("--effort {effort} isn't a level Codex takes."));
        return o;
    }
    if let Some(session) = options.session.as_deref().filter(|s| !valid_session_id(s)) {
        o.error = Some(format!("{session} isn't a Codex session id."));
        return o;
    }
    let mut options = options.clone();
    options.prompt = handoff::brief(
        &handoff::with_checks(
            &handoff::with_rules(&options.prompt, options.write, true),
            &options.commands,
        ),
        options.timeout,
        SystemTime::now(),
    );
    let options = &options;
    if !cfg!(target_os = "macos") && options.prompt.len() > MAX_PROMPT_BYTES {
        o.error = Some(format!(
            "The prompt is over {} KB; put the long part in a file and tell Codex to read it.",
            MAX_PROMPT_BYTES / 1024
        ));
        return o;
    }
    let home = private.unwrap_or(&deps.codex_home);
    let mut spec = spec(options, deps, codex, home);
    if private.is_some() {
        let index = if options.session.is_some() { 2 } else { 1 };
        spec.args.splice(
            index..index,
            ["-c".into(), r#"cli_auth_credentials_store="file""#.into()],
        );
    }
    let mut supervisor =
        match seat.map(|seat| super::seat_supervisor::Supervisor::start(&deps.seat_shell, seat)) {
            Some(Ok(supervisor)) => Some(supervisor),
            Some(Err(why)) => {
                o.warnings
                    .push(words::codex_seat_unsupervised(&why.to_string()));
                #[cfg(unix)]
                {
                    use std::os::fd::AsRawFd;
                    spec.keep_fd = seat.map(|seat| seat.as_raw_fd());
                }
                None
            }
            None => None,
        };
    let process = match deps.codex.spawn(&spec) {
        Ok(p) => p,
        Err(e) => {
            if let Some(supervisor) = supervisor {
                supervisor.settle();
            }
            o.error = Some(e.0);
            return o;
        }
    };
    let noted = private.zip(process.pid()).is_some_and(|(dir, pid)| {
        crate::tools::codex::process::start_of(pid).is_some_and(|start| {
            crate::accounts::codex::store::delegate::note_child(dir, pid, start)
        })
    });
    if let (Some(watching), Some(pid)) = (supervisor.as_mut(), process.pid()) {
        if !watching.watch(pid) {
            o.warnings.push(words::codex_seat_unwatched().into());
        }
    }

    let timed_out = Arc::new(AtomicBool::new(false));
    let (finished_tx, finished_rx) = channel::<()>();
    let watcher = {
        let (process, timed_out, deps) = (process.clone(), timed_out.clone(), deps.clone());
        let timeout = options.timeout;
        std::thread::spawn(move || watch(process, &deps, timeout, timed_out, finished_rx))
    };

    let mut seen = Seen {
        session: options.session.clone(),
        ..Seen::default()
    };
    let mut stderr_line: Option<String> = None;
    let mut quota_error: Option<String> = None;
    let exit: ExitInfo = loop {
        match process.next() {
            Next::Line(line) => match line.stream {
                Stream::Out => read_event(&line.text, &mut seen, deps, options),
                Stream::Err => {
                    if deps.reply_limits && super::quota::detect(&line.text).is_some() {
                        quota_error = Some(line.text);
                    } else if line.text.contains("rror") {
                        stderr_line = Some(line.text);
                    }
                }
            },
            Next::Exited(info) => break info,
        }
    };
    drop(finished_tx);
    let _ = watcher.join();
    if let Some(supervisor) = supervisor {
        supervisor.settle();
    }
    if let Some(dir) = private.filter(|_| noted) {
        let _ = std::fs::remove_file(dir.join(crate::accounts::codex::store::delegate::SEAT_PID));
    }

    o.session = seen.session;
    o.reply = seen.reply;
    o.tokens = seen.tokens;
    o.timed_out = timed_out.load(Ordering::SeqCst);
    if o.timed_out {
        o.error = Some(format!("Stopped after {} s.", options.timeout.as_secs()));
    } else if let Some(error) = quota_error.or_else(|| {
        seen.last_error
            .as_ref()
            .filter(|text| deps.reply_limits && super::quota::detect(text).is_some())
            .cloned()
    }) {
        o.error = Some(error);
    } else if exit.code != Some(0) {
        o.error = Some(
            seen.last_error
                .or(stderr_line)
                .unwrap_or_else(|| match exit.code {
                    Some(code) => format!("Codex exited with code {code}."),
                    None => "Codex was stopped.".into(),
                }),
        );
    }
    if let Some(session) = &o.session {
        let root = private.map(|dir| dir.join("generated_images"));
        o.media = media::session_media(
            root.as_ref().unwrap_or(&deps.codex_media_root),
            session,
            since,
        )
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    }
    o.seconds = started.elapsed().as_secs_f64();
    o.wrapped_up = handoff::wrapped_up(&o, options.timeout);
    o
}

#[cfg(test)]
#[path = "codex_run_tests.rs"]
mod tests;
