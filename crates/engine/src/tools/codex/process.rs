use super::plan::{ExitInfo, TurnSpec};
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolLine {
    pub stream: Stream,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Line(ToolLine),
    Exited(ExitInfo),
}

pub trait ToolProcess: Send + Sync {
    fn next(&self) -> Next;
    fn interrupt(&self);
    fn terminate(&self) {
        self.interrupt();
    }
    fn kill(&self) {
        self.terminate();
    }
    fn pid(&self) -> Option<u32> {
        None
    }
    fn own_group(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnError(pub String);

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "couldn't start it: {}", self.0)
    }
}

impl std::error::Error for SpawnError {}

pub trait ToolSpawner: Send + Sync {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError>;
}

pub const MAX_LINE_BYTES: usize = 1024 * 1024;

const DRAIN_GRACE: Duration = Duration::from_millis(300);

pub fn read_capped_lines(reader: impl Read, cap: usize, mut emit: impl FnMut(String) -> bool) {
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    let mut line: Vec<u8> = Vec::new();
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) | Err(_) => break,
            Ok(chunk) => chunk,
        };
        let (take, newline) = match chunk.iter().position(|b| *b == b'\n') {
            Some(at) => (at, true),
            None => (chunk.len(), false),
        };
        let room = cap.saturating_sub(line.len());
        line.extend_from_slice(&chunk[..take.min(room)]);
        reader.consume(take + usize::from(newline));
        if newline {
            let text = String::from_utf8_lossy(&line)
                .trim_end_matches('\r')
                .to_string();
            line.clear();
            if !emit(text) {
                return;
            }
        }
    }
    if !line.is_empty() {
        emit(String::from_utf8_lossy(&line).into_owned());
    }
}

enum Msg {
    Line(ToolLine),
    Exit(ExitInfo),
}

pub struct RealSpawner;

impl ToolSpawner for RealSpawner {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        if let Some(why) = crate::tools::folder::gone(&spec.cwd) {
            return Err(SpawnError(why));
        }
        let mut command = std::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(if spec.stdin.is_some() {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        command.env_remove("NO_COLOR");
        notchling_platform::caller_env::drop_from(&mut command);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            if spec.own_group {
                command.process_group(0);
            }
            let keep = spec.keep_fd;
            unsafe {
                command.pre_exec(move || {
                    libc::signal(libc::SIGINT, libc::SIG_DFL);
                    if let Some(fd) = keep {
                        let flags = libc::fcntl(fd, libc::F_GETFD);
                        if flags < 0
                            || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0
                        {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
        for (key, value) in &spec.env {
            match value {
                Some(v) => command.env(key, v),
                None => command.env_remove(key),
            };
        }
        let mut child = command.spawn().map_err(|e| SpawnError(e.to_string()))?;
        let pid = child.id();
        if let (Some(mut input), Some(text)) = (child.stdin.take(), spec.stdin.clone()) {
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = input.write_all(text.as_bytes());
            });
        }
        let leader_start = if spec.own_group { start_of(pid) } else { None };
        let (tx, rx) = channel();
        let readers = Arc::new(AtomicUsize::new(2));
        if let Some(out) = child.stdout.take() {
            pump(out, Stream::Out, tx.clone(), readers.clone());
        } else {
            readers.fetch_sub(1, Ordering::SeqCst);
        }
        if let Some(err) = child.stderr.take() {
            pump(err, Stream::Err, tx.clone(), readers.clone());
        } else {
            readers.fetch_sub(1, Ordering::SeqCst);
        }
        let child = Arc::new(Mutex::new(child));
        let waiting = child.clone();
        std::thread::spawn(move || wait_for_exit(&waiting, &readers, &tx));
        Ok(Arc::new(RealProcess {
            rx: Mutex::new(rx),
            exit: Mutex::new(None),
            pid,
            child,
            group: spec.own_group,
            leader_start,
        }))
    }
}

fn pump(
    source: impl Read + Send + 'static,
    stream: Stream,
    tx: Sender<Msg>,
    alive: Arc<AtomicUsize>,
) {
    std::thread::spawn(move || {
        read_capped_lines(source, MAX_LINE_BYTES, |text| {
            tx.send(Msg::Line(ToolLine { stream, text })).is_ok()
        });
        alive.fetch_sub(1, Ordering::SeqCst);
    });
}

fn wait_for_exit(child: &Mutex<std::process::Child>, readers: &AtomicUsize, tx: &Sender<Msg>) {
    let status = loop {
        let polled = child.lock().unwrap_or_else(|e| e.into_inner()).try_wait();
        match polled {
            Ok(Some(status)) => break Some(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    let until = Instant::now() + DRAIN_GRACE;
    while readers.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let info = status.map_or(
        ExitInfo {
            code: None,
            signaled: false,
        },
        exit_info,
    );
    let _ = tx.send(Msg::Exit(info));
}

#[cfg(unix)]
fn exit_info(status: std::process::ExitStatus) -> ExitInfo {
    use std::os::unix::process::ExitStatusExt;
    ExitInfo {
        code: status.code(),
        signaled: status.signal().is_some(),
    }
}

#[cfg(not(unix))]
fn exit_info(status: std::process::ExitStatus) -> ExitInfo {
    ExitInfo {
        code: status.code(),
        signaled: false,
    }
}

struct RealProcess {
    rx: Mutex<Receiver<Msg>>,
    exit: Mutex<Option<ExitInfo>>,
    pid: u32,
    child: Arc<Mutex<std::process::Child>>,
    group: bool,
    leader_start: Option<u64>,
}

#[cfg(unix)]
pub(crate) fn group_still_ours(running: bool, recorded: Option<u64>, now: Option<u64>) -> bool {
    running || now.is_none_or(|now| recorded == Some(now))
}

#[cfg(target_os = "macos")]
pub fn start_of(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok().filter(|p| *p > 0)?;
    // SAFETY: proc_bsdinfo is plain data; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (n == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(target_os = "linux")]
pub fn start_of(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

#[cfg(windows)]
pub fn start_of(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    // SAFETY: OpenProcess takes plain values and returns a handle we close below, or null.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the handle is open and each out pointer is a FILETIME that lives through the call.
    let ok = unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
    // SAFETY: the handle came from OpenProcess above and is closed once.
    unsafe { CloseHandle(handle) };
    (ok != 0).then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn start_of(_pid: u32) -> Option<u64> {
    None
}

impl ToolProcess for RealProcess {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn own_group(&self) -> bool {
        self.group && cfg!(unix)
    }

    fn next(&self) -> Next {
        let mut exit = self.exit.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(info) = *exit {
            return Next::Exited(info);
        }
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        let info = match rx.recv() {
            Ok(Msg::Line(line)) => return Next::Line(line),
            Ok(Msg::Exit(info)) => info,
            Err(_) => ExitInfo {
                code: None,
                signaled: false,
            },
        };
        *exit = Some(info);
        Next::Exited(info)
    }

    fn interrupt(&self) {
        #[cfg(unix)]
        self.signal(libc::SIGINT);
        #[cfg(not(unix))]
        self.signal(0);
    }

    fn terminate(&self) {
        #[cfg(unix)]
        self.signal(libc::SIGTERM);
        #[cfg(not(unix))]
        self.signal(0);
    }

    fn kill(&self) {
        #[cfg(unix)]
        self.signal(libc::SIGKILL);
        #[cfg(not(unix))]
        self.signal(0);
    }
}

impl RealProcess {
    fn signal(&self, signal: i32) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let running = matches!(child.try_wait(), Ok(None));
        #[cfg(unix)]
        {
            if let Ok(pid) = i32::try_from(self.pid) {
                if self.group {
                    if !group_still_ours(running, self.leader_start, start_of(self.pid)) {
                        return;
                    }
                    // SAFETY: `killpg` takes a group id and a signal number and touches no memory;
                    // the group id is the leader's pid, which stays reserved while the group has members.
                    unsafe {
                        libc::killpg(pid, signal);
                    }
                } else if running {
                    // SAFETY: `kill` takes a pid and a signal number and touches no memory; the child
                    // has not been reaped (checked above, under the lock that reaps it).
                    unsafe {
                        libc::kill(pid, signal);
                    }
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (self.pid, signal, self.group, self.leader_start);
            if running {
                let _ = child.kill();
            }
        }
    }
}

#[cfg(all(test, unix))]
#[path = "process_tests.rs"]
mod tests;
