use super::client::{Handler, McpError, Wire};
use super::mask;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const STARTED_MARK: &str = "notchling-mcp-started";
const MAX_LINE: u64 = 16 * 1024 * 1024;
const STDERR_KEEP: usize = 8 * 1024;
const TICK: Duration = Duration::from_millis(50);
const INCOMING: usize = 1024;

pub type Notes = Arc<Mutex<Vec<String>>>;

pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

enum Incoming {
    Message(Value),
    End,
}

pub struct StdioWire {
    child: Child,
    out: Option<Sender<String>>,
    rx: Receiver<Incoming>,
    err: Arc<Mutex<Vec<u8>>>,
    ended: bool,
    reported: bool,
    closed: bool,
    log: Option<(Notes, String)>,
    started: Arc<OnceLock<Instant>>,
    start_allowance: Option<Duration>,
}

fn reader(from: impl Read + Send + 'static, tx: SyncSender<Incoming>) {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        loop {
            let mut line = Vec::new();
            match from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if line.last() != Some(&b'\n') && line.len() as u64 >= MAX_LINE {
                break;
            }
            let Ok(message) = serde_json::from_slice::<Value>(line.trim_ascii()) else {
                continue;
            };
            if !message.is_object() {
                continue;
            }
            let notification =
                message.get("method").is_some() && message.get("id").is_none_or(Value::is_null);
            if notification {
                if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
                    tx.try_send(Incoming::Message(message))
                {
                    return;
                }
            } else if tx.send(Incoming::Message(message)).is_err() {
                return;
            }
        }
        let _ = tx.send(Incoming::End);
    });
}

fn note_start(kept: &mut Vec<u8>, started: &OnceLock<Instant>) {
    if started.get().is_some() {
        return;
    }
    let mark = format!("{STARTED_MARK}\n");
    let found = kept
        .windows(mark.len())
        .position(|window| window == mark.as_bytes());
    if let Some(at) = found {
        kept.drain(at..at + mark.len());
        let _ = started.set(Instant::now());
    }
}

fn keep_tail(
    from: impl Read + Send + 'static,
    into: Arc<Mutex<Vec<u8>>>,
    started: Arc<OnceLock<Instant>>,
) {
    std::thread::spawn(move || {
        let mut from = from;
        let mut buf = [0u8; 4096];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Ok(mut kept) = into.lock() {
                kept.extend_from_slice(&buf[..n]);
                note_start(&mut kept, &started);
                let over = kept.len().saturating_sub(STDERR_KEEP);
                kept.drain(..over);
            }
        }
    });
}

fn writer(mut to: impl Write + Send + 'static) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        for line in rx {
            if to.write_all(line.as_bytes()).is_err() || to.flush().is_err() {
                break;
            }
        }
    });
    tx
}

impl StdioWire {
    pub fn spawn(launch: &Launch, cwd: &Path) -> Result<StdioWire, String> {
        let program = resolve_program(&launch.program, &launch.env);
        let mut command = Command::new(&program);
        command
            .args(&launch.args)
            .env_clear()
            .envs(&launch.env)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Couldn't start {}: {e}", launch.program))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Couldn't open the pipes of {}.", launch.program));
        };
        let (tx, rx) = sync_channel(INCOMING);
        reader(stdout, tx);
        let err = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(OnceLock::new());
        keep_tail(stderr, err.clone(), started.clone());
        Ok(StdioWire {
            started,
            start_allowance: None,
            child,
            out: Some(writer(stdin)),
            rx,
            err,
            ended: false,
            reported: false,
            closed: false,
            log: None,
        })
    }

    pub fn with_log(mut self, notes: Notes, name: &str) -> StdioWire {
        self.log = Some((notes, name.to_string()));
        self
    }

    pub fn start_within(mut self, allowance: Duration) -> StdioWire {
        self.start_allowance = Some(allowance);
        self
    }

    fn limit_now(&self, limit: Instant) -> Instant {
        match (self.start_allowance, self.started.get()) {
            (Some(allowance), Some(started)) => limit.min(*started + allowance),
            _ => limit,
        }
    }

    fn report(&mut self) {
        if self.reported {
            return;
        }
        self.reported = true;
        let tail = mask::text(&self.stderr_tail());
        let Some((notes, name)) = &self.log else {
            return;
        };
        let text = if tail.is_empty() {
            format!("MCP server {name} stopped.")
        } else {
            format!("MCP server {name} stopped. Its last output:\n{tail}")
        };
        if let Ok(mut list) = notes.lock() {
            list.push(text);
        }
    }

    fn stopped(&mut self) -> McpError {
        std::thread::sleep(Duration::from_millis(30));
        self.report();
        match self.child.try_wait().ok().flatten().and_then(|s| s.code()) {
            Some(code) => McpError::Exited(code),
            None => McpError::Closed(String::new()),
        }
    }

    pub fn stderr_tail(&self) -> String {
        let bytes = self.err.lock().map(|b| b.clone()).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim();
        let start = text.len().saturating_sub(600);
        let start = (start..=text.len())
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(text.len());
        text[start..].trim().to_string()
    }

    fn send(&mut self, body: &Value) -> Result<(), McpError> {
        let mut line = body.to_string();
        line.push('\n');
        match &self.out {
            Some(out) if out.send(line).is_ok() => Ok(()),
            _ => Err(self.stopped()),
        }
    }

    fn dispatch(&mut self, message: &Value, on: Handler) {
        if let Some(reply) = on(message) {
            let _ = self.send(&reply);
        }
    }
}

fn is_reply(message: &Value, id: u64) -> bool {
    message.get("method").is_none() && message.get("id").and_then(Value::as_u64) == Some(id)
}

impl Wire for StdioWire {
    fn request(
        &mut self,
        id: u64,
        body: &Value,
        limit: Instant,
        cancel: &Arc<AtomicBool>,
        on: Handler,
    ) -> Result<Value, McpError> {
        if self.ended {
            return Err(self.stopped());
        }
        self.send(body)?;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(McpError::Cancelled);
            }
            let left = self
                .limit_now(limit)
                .saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(McpError::Timeout);
            }
            match self.rx.recv_timeout(left.min(TICK)) {
                Ok(Incoming::Message(m)) if is_reply(&m, id) => return Ok(m),
                Ok(Incoming::Message(m)) => self.dispatch(&m, on),
                Ok(Incoming::End) | Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    return Err(self.stopped());
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn notify(
        &mut self,
        body: &Value,
        _limit: Instant,
        _cancel: &Arc<AtomicBool>,
    ) -> Result<(), McpError> {
        self.send(body)
    }

    fn negotiated(&mut self, _version: &str) {
        self.start_allowance = None;
    }

    fn dead(&mut self) -> bool {
        let gone = self.ended || matches!(self.child.try_wait(), Ok(Some(_)));
        if gone {
            self.ended = true;
            self.report();
        }
        gone
    }

    fn poll(&mut self, on: Handler) {
        while let Ok(incoming) = self.rx.try_recv() {
            match incoming {
                Incoming::Message(m) => {
                    if m.get("method").is_some() {
                        self.dispatch(&m, on);
                    }
                }
                Incoming::End => self.ended = true,
            }
        }
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.out = None;
        #[cfg(windows)]
        kill_tree(self.child.id());
        let until = Instant::now() + Duration::from_millis(250);
        let mut exited = false;
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        #[cfg(unix)]
        kill_group(self.child.id());
        if !exited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Drop for StdioWire {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(unix)]
pub(super) fn kill_group(pid: u32) {
    let _ = Command::new("/bin/kill")
        .arg("-KILL")
        .arg("--")
        .arg(format!("-{pid}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(windows)]
fn kill_tree(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn resolve_program(program: &str, env: &BTreeMap<String, String>) -> String {
    if !cfg!(windows) || program.contains(['/', '\\']) {
        return program.to_string();
    }
    let lookup = |name: &str| {
        env.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let extensions = lookup("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD");
    for dir in std::env::split_paths(lookup("PATH").unwrap_or("")) {
        if program.contains('.') && dir.join(program).is_file() {
            return dir.join(program).display().to_string();
        }
        for ext in extensions.split(';').filter(|e| !e.is_empty()) {
            let candidate = dir.join(format!("{program}{ext}"));
            if candidate.is_file() {
                return candidate.display().to_string();
            }
        }
    }
    program.to_string()
}
