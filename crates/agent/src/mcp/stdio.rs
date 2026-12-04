use super::client::{Handler, McpError, Wire};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_LINE: u64 = 16 * 1024 * 1024;
const STDERR_KEEP: usize = 8 * 1024;
const TICK: Duration = Duration::from_millis(50);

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
}

fn reader(from: impl Read + Send + 'static, tx: Sender<Incoming>) {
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
            if message.is_object() && tx.send(Incoming::Message(message)).is_err() {
                return;
            }
        }
        let _ = tx.send(Incoming::End);
    });
}

fn keep_tail(from: impl Read + Send + 'static, into: Arc<Mutex<Vec<u8>>>) {
    std::thread::spawn(move || {
        let mut from = from;
        let mut buf = [0u8; 4096];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Ok(mut kept) = into.lock() {
                kept.extend_from_slice(&buf[..n]);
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
        let mut command = Command::new(&launch.program);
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
        let (tx, rx) = channel();
        reader(stdout, tx);
        let err = Arc::new(Mutex::new(Vec::new()));
        keep_tail(stderr, err.clone());
        Ok(StdioWire {
            child,
            out: Some(writer(stdin)),
            rx,
            err,
            ended: false,
        })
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
            _ => Err(McpError::Closed(self.stderr_tail())),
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
            return Err(McpError::Closed(self.stderr_tail()));
        }
        self.send(body)?;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(McpError::Cancelled);
            }
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(McpError::Timeout);
            }
            match self.rx.recv_timeout(left.min(TICK)) {
                Ok(Incoming::Message(m)) if is_reply(&m, id) => return Ok(m),
                Ok(Incoming::Message(m)) => self.dispatch(&m, on),
                Ok(Incoming::End) | Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    std::thread::sleep(Duration::from_millis(30));
                    return Err(McpError::Closed(self.stderr_tail()));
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
        self.out = None;
        let until = Instant::now() + Duration::from_millis(250);
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        #[cfg(unix)]
        kill_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for StdioWire {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    let _ = Command::new("/bin/kill")
        .arg("-KILL")
        .arg("--")
        .arg(format!("-{pid}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
