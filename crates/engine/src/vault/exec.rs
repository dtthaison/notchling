use super::runner::{command_for, exit_code, pump, signalled, Verdict, COULD_NOT_RUN};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const MAX_OUTPUT: usize = 300 * 1024;
pub const RUN_LIMIT: Duration = Duration::from_secs(30 * 60);
pub const STOPPED_RUN: i32 = 125;
const DEFAULT_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const TICK: Duration = Duration::from_millis(50);
const CALM_TICK: Duration = Duration::from_millis(250);
const CALM_AFTER: Duration = Duration::from_secs(10);
const GRACE: Duration = Duration::from_secs(3);
const QUIT_GRACE: Duration = Duration::from_secs(1);
const QUIT_TICK: Duration = Duration::from_millis(20);

#[derive(Default)]
struct Listed {
    ids: BTreeSet<u32>,
    closing: bool,
}

#[derive(Default)]
pub struct Groups(Mutex<Listed>);

pub static RUNNING: Groups = Groups::new();

pub struct Kept<'a> {
    groups: &'a Groups,
    pid: u32,
}

impl Drop for Kept<'_> {
    fn drop(&mut self) {
        self.groups.listed().ids.remove(&self.pid);
    }
}

impl Groups {
    pub const fn new() -> Groups {
        Groups(Mutex::new(Listed {
            ids: BTreeSet::new(),
            closing: false,
        }))
    }

    fn listed(&self) -> MutexGuard<'_, Listed> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn keep(&self, pid: u32) -> Kept<'_> {
        let mut listed = self.listed();
        listed.ids.insert(pid);
        if listed.closing {
            end_group(pid);
        }
        Kept { groups: self, pid }
    }

    pub fn holds(&self, pid: u32) -> bool {
        self.listed().ids.contains(&pid)
    }

    pub fn closing(&self) -> bool {
        self.listed().closing
    }

    pub fn end_all(&self) {
        let ids: Vec<u32> = {
            let mut listed = self.listed();
            listed.closing = true;
            listed.ids.iter().copied().collect()
        };
        ids.iter().for_each(|pid| ask_group(*pid));
        let by = Instant::now() + QUIT_GRACE;
        while Instant::now() < by && ids.iter().any(|pid| self.holds(*pid) && group_left(*pid)) {
            std::thread::sleep(QUIT_TICK);
        }
        ids.iter()
            .filter(|pid| self.holds(**pid))
            .for_each(|pid| end_group(*pid));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub exit: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub cut: bool,
}

impl Ran {
    pub fn to_json(&self) -> Value {
        json!({
            "exit": self.exit,
            "stdout": STANDARD.encode(&self.stdout),
            "stderr": STANDARD.encode(&self.stderr),
            "cut": self.cut,
        })
    }

    pub fn from_json(value: &Value) -> Option<Ran> {
        let bytes = |key: &str| -> Option<Vec<u8>> {
            STANDARD.decode(value.get(key)?.as_str()?.as_bytes()).ok()
        };
        Some(Ran {
            exit: i32::try_from(value.get("exit")?.as_i64()?).ok()?,
            stdout: bytes("stdout")?,
            stderr: bytes("stderr")?,
            cut: value.get("cut").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    pub fn stopped() -> Ran {
        Ran {
            exit: STOPPED_RUN,
            ..Ran::default()
        }
    }

    fn failed(line: String) -> Ran {
        Ran {
            exit: COULD_NOT_RUN,
            stdout: Vec::new(),
            stderr: line.into_bytes(),
            cut: false,
        }
    }
}

struct Capped {
    buf: Vec<u8>,
    max: usize,
    cut: bool,
}

impl Capped {
    fn new(max: usize) -> Capped {
        Capped {
            buf: Vec::new(),
            max,
            cut: false,
        }
    }
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let room = self.max.saturating_sub(self.buf.len());
        if data.len() > room {
            self.cut = true;
        }
        self.buf.extend_from_slice(&data[..data.len().min(room)]);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn prepared(request: &Run, secrets: &BTreeMap<String, String>) -> Option<Command> {
    let mut command = command_for(&request.argv)?;
    command.env_clear().envs(&request.env);
    if !request.env.contains_key("PATH") {
        command.env("PATH", DEFAULT_PATH);
    }
    command.envs(secrets);
    if let Some(cwd) = &request.cwd {
        command.current_dir(cwd);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    own_group(&mut command);
    Some(command)
}

pub(super) fn tick(age: Duration, long: bool) -> Duration {
    if long && age > CALM_AFTER {
        CALM_TICK
    } else {
        TICK
    }
}

pub(super) struct Ended {
    pub exit: i32,
    pub revoked: bool,
    pub whole: bool,
}

pub(super) fn ran_to_its_end(status: ExitStatus, pid: u32, groups: &Groups) -> bool {
    !signalled(status) && !group_left(pid) && !groups.closing()
}

pub(super) fn wait(
    child: &mut Child,
    limit: Option<Duration>,
    still: &(dyn Fn() -> bool + Sync),
    (on_revoke, long): (&dyn Fn(), bool),
) -> Ended {
    let pid = child.id();
    let started = Instant::now();
    let mut withheld = false;
    let mut whole = false;
    let exit = loop {
        let revoked = !still();
        if revoked || limit.is_some_and(|limit| started.elapsed() >= limit) {
            if revoked {
                on_revoke();
            }
            ask_group(pid);
            let by = Instant::now() + GRACE;
            while Instant::now() < by && (matches!(child.try_wait(), Ok(None)) || group_left(pid)) {
                std::thread::sleep(TICK);
            }
            end_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            withheld = revoked;
            break STOPPED_RUN;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                whole = ran_to_its_end(status, pid, &RUNNING);
                break exit_code(status);
            }
            Ok(None) => {}
            Err(_) => break COULD_NOT_RUN,
        }
        std::thread::sleep(tick(started.elapsed(), long));
    };
    end_group(pid);
    Ended {
        exit,
        revoked: withheld,
        whole,
    }
}

pub fn run(
    request: &Run,
    secrets: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    limit: Duration,
    still: &(dyn Fn() -> bool + Sync),
) -> Ran {
    let Some(mut command) = prepared(request, secrets) else {
        return Ran::failed("No command to run.\n".to_string());
    };
    command.stdin(Stdio::null());
    if !still() {
        return Ran::stopped();
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Ran::failed(format!("Couldn't run {}: {e}\n", request.argv[0])),
    };
    let pid = child.id();
    let kept = RUNNING.keep(pid);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        end_group(pid);
        let _ = child.kill();
        let _ = child.wait();
        return Ran::failed("Couldn't read the command's output.\n".to_string());
    };
    let mut out = Capped::new(MAX_OUTPUT);
    let mut err = Capped::new(MAX_OUTPUT);
    let verdict = Verdict::default();
    let Ended { exit, revoked, .. } = std::thread::scope(|scope| {
        let (o, e, verdict) = (&mut out, &mut err, &verdict);
        scope.spawn(move || pump(stdout, hide, o, verdict));
        scope.spawn(move || pump(stderr, hide, e, verdict));
        let ended = wait(&mut child, Some(limit), still, (&|| {}, false));
        drop(kept);
        verdict.set(ended.whole);
        ended
    });
    if revoked || (exit != STOPPED_RUN && !still()) {
        return Ran::stopped();
    }
    let cut = out.cut || err.cut;
    Ran {
        exit,
        stdout: out.buf,
        stderr: err.buf,
        cut,
    }
}

#[cfg(unix)]
fn own_group(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
fn own_group(_: &mut std::process::Command) {}

#[cfg(unix)]
fn signal_group(pid: u32, signal: libc::c_int) -> bool {
    match libc::pid_t::try_from(pid) {
        Ok(pid) if pid > 0 => unsafe { libc::kill(-pid, signal) == 0 },
        _ => false,
    }
}

#[cfg(unix)]
fn group_left(pid: u32) -> bool {
    signal_group(pid, 0)
}

#[cfg(not(unix))]
fn group_left(_: u32) -> bool {
    false
}

#[cfg(unix)]
fn ask_group(pid: u32) {
    signal_group(pid, libc::SIGTERM);
}

#[cfg(unix)]
fn end_group(pid: u32) {
    signal_group(pid, libc::SIGKILL);
}

#[cfg(not(unix))]
fn ask_group(_: u32) {}

#[cfg(not(unix))]
fn end_group(_: u32) {}
