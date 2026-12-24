use super::config::valid_header_name;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub(super) const LIMIT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 64 * 1024;
const MAX_HEADERS: usize = 64;

#[cfg_attr(not(unix), allow(dead_code))]
pub(super) struct Ask<'a> {
    pub command: &'a str,
    pub name: &'a str,
    pub url: &'a str,
    pub folder: &'a Path,
    pub env: &'a BTreeMap<String, String>,
    pub limit: Duration,
    pub cancel: &'a AtomicBool,
}

#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    Start,
    Exit(Option<i32>),
    Timeout,
    Cancelled,
    Shape,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Start if cfg!(unix) => f.write_str("couldn't be started"),
            Why::Start => {
                f.write_str("couldn't be started: a headers command needs macOS or Linux for now")
            }
            Why::Exit(Some(code)) => write!(f, "failed (exit {code})"),
            Why::Exit(None) => f.write_str("failed (stopped by a signal)"),
            Why::Timeout => write!(f, "didn't finish in {} seconds", LIMIT.as_secs()),
            Why::Cancelled => f.write_str("was cancelled"),
            Why::Shape => f.write_str("didn't print a JSON object of header names and values"),
        }
    }
}

#[cfg(not(unix))]
pub(super) fn run(_ask: &Ask) -> Result<Vec<(String, String)>, Why> {
    Err(Why::Start)
}

#[cfg(unix)]
pub(super) fn run(ask: &Ask) -> Result<Vec<(String, String)>, Why> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::Ordering;

    if ask.cancel.load(Ordering::SeqCst) {
        return Err(Why::Cancelled);
    }
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(ask.command)
        .current_dir(ask.folder)
        .env_clear()
        .envs(ask.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    for prefix in ["CLAUDE_CODE", "NOTCHLING"] {
        command.env(format!("{prefix}_MCP_SERVER_NAME"), ask.name);
        command.env(format!("{prefix}_MCP_SERVER_URL"), ask.url);
    }
    let mut child = command.spawn().map_err(|_| Why::Start)?;
    let printed = collect(&mut child, ask);
    if !matches!(&printed, Ok((_, _, true))) {
        super::stdio::kill_group(child.id());
    }
    let (status, bytes, _) = match printed {
        Ok(done) => done,
        Err(why) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(why);
        }
    };
    if !status.success() {
        return Err(Why::Exit(status.code()));
    }
    headers(&bytes)
}

#[cfg(unix)]
fn collect(
    child: &mut std::process::Child,
    ask: &Ask,
) -> Result<(std::process::ExitStatus, Vec<u8>, bool), Why> {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};
    use std::time::Instant;

    const STEP: Duration = Duration::from_millis(10);
    const GRACE: Duration = Duration::from_millis(500);

    let mut pipe = child.stdout.take().ok_or(Why::Start)?;
    let (send, receive) = sync_channel::<Vec<u8>>(4);
    std::thread::spawn(move || {
        let mut piece = [0_u8; 4096];
        while let Ok(n) = pipe.read(&mut piece) {
            if n == 0 || send.send(piece[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let mut bytes = Vec::new();
    let mut ended = None;
    let mut closed = false;
    loop {
        if ask.cancel.load(Ordering::SeqCst) {
            return Err(Why::Cancelled);
        }
        if ended.is_none() {
            let status = child.try_wait().map_err(|_| Why::Start)?;
            ended = status.map(|status| (status, Instant::now()));
        }
        if let Some((status, at)) = ended {
            if closed || at.elapsed() >= GRACE {
                return Ok((status, bytes, closed));
            }
        } else if started.elapsed() >= ask.limit {
            return Err(Why::Timeout);
        }
        match receive.recv_timeout(STEP) {
            Ok(piece) => {
                bytes.extend(piece);
                if bytes.len() > MAX_OUTPUT {
                    return Err(Why::Shape);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                closed = true;
                if ended.is_none() {
                    std::thread::sleep(STEP);
                }
            }
        }
    }
}

#[cfg(unix)]
fn headers(bytes: &[u8]) -> Result<Vec<(String, String)>, Why> {
    let Ok(Value::Object(map)) = serde_json::from_slice(bytes) else {
        return Err(Why::Shape);
    };
    if map.len() > MAX_HEADERS {
        return Err(Why::Shape);
    }
    map.into_iter()
        .map(|(name, value)| match value {
            Value::String(value)
                if valid_header_name(&name) && !value.contains(['\r', '\n', '\0']) =>
            {
                Ok((name, value))
            }
            _ => Err(Why::Shape),
        })
        .collect()
}
