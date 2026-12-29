use crate::checks_project::{git_lines, project_of};
use notchling_engine::delegate::deps::{EndChecks, Ended, GateAsk, ReviewLoop, Reviewed};
use notchling_engine::delegate::review_loop::{changes_in, REVIEW_LINE};
use notchling_local_api::{ops, ApiError, Client, ClientKind};
use notchling_work::checks::gate::{could_not_run, summary};
use notchling_work::checks::runner::{RunResult, Verdict};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

pub const FULL_SET: &str = "full";
const MERGE_MARK: &str = "recommended by ";
pub const REVIEW_STEP: &str = "review";
pub const FULL_WAIT: Duration = Duration::from_secs(2 * 60 * 60 + 60);
const STOP_POLL: Duration = Duration::from_millis(200);

pub fn ended_of(reply: &Value) -> Option<Ended> {
    let result = reply.get("run")?.get("result")?.clone();
    let result: RunResult = serde_json::from_value(result).ok()?;
    Some(match result.verdict {
        Verdict::Pass | Verdict::Skipped => match approved_by(&result) {
            Some(model) => Ended::Approved(model),
            None => Ended::Green,
        },
        _ => match (could_not_run(&result), review_of(&result)) {
            (Some(notice), _) => Ended::Skipped(notice),
            (None, Some(review)) => Ended::Changes(review),
            (None, None) => Ended::Failed(summary(&result)),
        },
    })
}

pub fn approved_by(result: &RunResult) -> Option<String> {
    result
        .steps
        .iter()
        .filter(|s| s.id == REVIEW_STEP && s.verdict == Verdict::Pass)
        .find_map(|step| approved_in(&step.output))
}

pub fn approved_in(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let line = line.trim();
        if !line.to_ascii_lowercase().starts_with(REVIEW_LINE) {
            return None;
        }
        let at = line.find(MERGE_MARK)?;
        line[at + MERGE_MARK.len()..]
            .split_whitespace()
            .next()
            .map(|word| {
                word.trim_end_matches(|c: char| !c.is_alphanumeric())
                    .to_string()
            })
            .filter(|word| !word.is_empty())
    })
}

pub fn review_of(result: &RunResult) -> Option<Reviewed> {
    result
        .steps
        .iter()
        .filter(|s| s.verdict != Verdict::Pass && s.verdict != Verdict::Skipped)
        .find_map(|step| {
            let by = changes_in(&step.output)?;
            Some(Reviewed {
                by,
                findings: step.output.trim().to_string(),
                summary: summary(result),
            })
        })
}

pub fn folder_state(folder: &Path) -> Option<String> {
    let root = project_of(folder)?;
    tree_with_untracked(&root)
        .or_else(|| git_lines(&root, &["stash", "create"])?.into_iter().next())
        .or_else(|| git_lines(&root, &["rev-parse", "HEAD"])?.into_iter().next())
}

fn tree_with_untracked(root: &Path) -> Option<String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let index = std::env::temp_dir().join(format!(
        "nl-folder-state-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let run = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_INDEX_FILE", &index)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
    };
    let tree = run(&["read-tree", "HEAD"])
        .and_then(|_| run(&["add", "-A", "--", ":/"]))
        .and_then(|_| run(&["write-tree"]))
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let _ = std::fs::remove_file(&index);
    tree
}

pub fn review_loop(socket: PathBuf) -> ReviewLoop {
    ReviewLoop {
        gate: Arc::new(
            move |folder: &Path, ask: &GateAsk, left: Duration, stop: &AtomicBool| {
                run_gate(&socket, folder, ask, left, stop)
            },
        ),
        state: Arc::new(folder_state),
    }
}

pub fn skipped_of(error: &ApiError) -> Ended {
    let why = error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or(error.code.as_str());
    Ended::Skipped(why.to_string())
}

pub fn plain(path: PathBuf) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) else {
        return path;
    };
    let b = rest.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if drive {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn real(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().map(plain)
}

pub fn main_project(root: &Path) -> Option<PathBuf> {
    let root = real(root)?;
    let lines = git_lines(
        &root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?;
    let [top, common] = lines.as_slice() else {
        return None;
    };
    let top = real(Path::new(top))?;
    let main = real(PathBuf::from(common).parent()?)?;
    if main == top {
        return None;
    }
    let inside = root.strip_prefix(&top).ok()?;
    if inside.as_os_str().is_empty() {
        Some(main)
    } else {
        Some(main.join(inside))
    }
}

pub fn full_args(root: &Path) -> Value {
    match main_project(root) {
        Some(main) => json!({
            "path": main.display().to_string(),
            "set": FULL_SET,
            "in": root.display().to_string(),
        }),
        None => json!({"path": root.display().to_string(), "set": FULL_SET}),
    }
}

pub fn gate_args(root: &Path, ask: &GateAsk) -> Value {
    let mut args = full_args(root);
    if let Some(since) = ask.since.as_deref().filter(|s| !s.is_empty()) {
        args["since"] = json!(since);
    }
    let by: Vec<&str> = ask
        .not_by
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if !by.is_empty() {
        args["notBy"] = json!(by.join(","));
    }
    args
}

pub fn job_args(root: &Path, folder: &Path, ask: &GateAsk) -> Value {
    let mut args = gate_args(root, ask);
    args["jobFolder"] = json!(folder.display().to_string());
    args
}

pub fn run_full(socket: &Path, folder: &Path, left: Duration, stop: &AtomicBool) -> Option<Ended> {
    run_gate(socket, folder, &GateAsk::default(), left, stop)
}

pub fn run_gate(
    socket: &Path,
    folder: &Path,
    ask: &GateAsk,
    left: Duration,
    stop: &AtomicBool,
) -> Option<Ended> {
    let root = project_of(folder)?;
    let args = job_args(&root, folder, ask);
    let socket = socket.to_path_buf();
    let wait = left.min(FULL_WAIT);
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let reply = Client::connect(&socket, ClientKind::Cli, env!("CARGO_PKG_VERSION"))
            .map_err(|_| Ended::Skipped("no_daemon".into()))
            .and_then(|mut client| {
                client.set_timeout(wait);
                client.call(ops::CHECKS_RUN, args).map_err(|e| match e {
                    notchling_local_api::ClientError::Api(error) => skipped_of(&error),
                    _ => Ended::Skipped("no_daemon".into()),
                })
            });
        let _ = send.send(reply);
    });
    let until = std::time::Instant::now() + wait;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Some(Ended::Skipped("stopped".into()));
        }
        let now = std::time::Instant::now();
        if now >= until {
            return Some(Ended::Skipped("timeout".into()));
        }
        match recv.recv_timeout(STOP_POLL.min(until - now)) {
            Ok(Ok(reply)) => {
                return Some(ended_of(&reply).unwrap_or(Ended::Skipped("no_result".into())))
            }
            Ok(Err(ended)) => return Some(ended),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Some(Ended::Skipped("no_daemon".into()))
            }
        }
    }
}

pub fn end_checks(socket: PathBuf) -> EndChecks {
    Arc::new(move |folder: &Path, left: Duration, stop: &AtomicBool| {
        run_full(&socket, folder, left, stop)
    })
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "checks_tests.rs"]
pub mod delegate_checks_tests;
