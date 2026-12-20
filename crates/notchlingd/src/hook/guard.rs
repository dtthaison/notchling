use crate::hook_bots::deny_value;
#[cfg(unix)]
use crate::hook_fence::read_fd_within;
use crate::layout::Layout;
use notchling_engine::guard::decide::record_with_policy;
use notchling_engine::guard::rules::Limits;
use notchling_engine::guard::{self, Action, Would};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_INPUT: u64 = 2 * 1024 * 1024;
pub const DEADLINE: Duration = Duration::from_millis(200);

fn clock() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

pub(crate) fn bounded<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    limit: Duration,
) -> Option<T> {
    let deadline = Instant::now() + limit;
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("hook-guard".into())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .ok()?;
    rx.recv_timeout(deadline.checked_duration_since(Instant::now())?)
        .ok()
}

pub fn process(
    input: Vec<u8>,
    dir: PathBuf,
    now: f64,
    limit: Duration,
) -> Option<(Limits, Vec<Would>)> {
    bounded(move || record_with_policy(&input, &dir, now), limit).flatten()
}

pub fn guard_dir(layout: &Layout) -> PathBuf {
    layout.data_dir.join(guard::DIR)
}

fn deny_reason(would: &Would) -> &'static str {
    match would.reason {
        "fable-not-hardest" => "Fable is for [hardest] work only: use opus for [judge], or put the reason in the tag, like [judge up: two fixes failed].",
        "builders-at-cap" => "The builder limit is reached, so let a running builder finish before starting another.",
        "premium-routine" => "Use sonnet for routine work, or put the reason in the tag, like [code up: two fixes failed].",
        "premium-untagged" => "Use sonnet, or start the description with a role tag, like [judge] or [code up: two fixes failed].",
        "sleep-loop" => "Wait for the background task's completion notification instead of polling with sleep.",
        "long-sleep" => "Wait for the background task's completion notification instead of running a long sleep.",
        _ => "The cost guard denied this call.",
    }
}

pub fn run_in(
    dir: &Path,
    read: impl FnOnce(Duration) -> Option<Vec<u8>>,
    emit: impl FnOnce(&[u8], Instant),
) -> i32 {
    let deadline = Instant::now() + DEADLINE;
    if let Some(text) = answer(dir, read, deadline).filter(|_| Instant::now() < deadline) {
        emit(&text, deadline);
    }
    0
}

fn answer(
    dir: &Path,
    read: impl FnOnce(Duration) -> Option<Vec<u8>>,
    deadline: Instant,
) -> Option<Vec<u8>> {
    let input = read(DEADLINE)?;
    let left = deadline.checked_duration_since(Instant::now())?;
    let (limits, woulds) = process(input, dir.to_path_buf(), clock(), left)?;
    if !limits.block {
        return None;
    }
    let blocked = woulds.iter().find(|w| w.action == Action::Block)?;
    serde_json::to_vec(&deny_value(deny_reason(blocked))).ok()
}

#[cfg(unix)]
pub(crate) fn write_stdout(text: &[u8], deadline: Instant) {
    let Some(left) = deadline.checked_duration_since(Instant::now()) else {
        return;
    };
    let text = text.to_vec();
    let _ = bounded(move || write_nonblocking(&text, deadline), left);
}

#[cfg(unix)]
fn write_nonblocking(text: &[u8], deadline: Instant) {
    let fd = libc::STDOUT_FILENO;
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1 {
        return;
    }
    if Instant::now() < deadline {
        unsafe { libc::write(fd, text.as_ptr().cast(), text.len()) };
    }
    unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
}

#[cfg(not(unix))]
pub(crate) fn write_stdout(_text: &[u8], _deadline: Instant) {}

#[cfg(unix)]
pub(crate) fn read_stdin(limit: Duration) -> Option<Vec<u8>> {
    read_fd_within(0, limit, MAX_INPUT + 1).filter(|input| input.len() as u64 <= MAX_INPUT)
}

#[cfg(not(unix))]
pub(crate) fn read_stdin(_limit: Duration) -> Option<Vec<u8>> {
    None
}

pub fn run(layout: &Layout) -> i32 {
    run_in(&guard_dir(layout), read_stdin, write_stdout)
}
