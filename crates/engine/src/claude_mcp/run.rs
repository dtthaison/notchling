use super::argv::login_argv;
use super::parse::{login_url, strip_terminal};
use crate::delegate::claude_run::find_binary;
use crate::terminal::{Pty, PtyCommand, ReadOutcome};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const KEEP: u64 = 1 << 20;
const DRAIN_WAIT: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn binary(home: &Path) -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    find_binary(home, &path, Path::is_file)
}

fn drain<R: Read + Send + 'static>(from: Option<R>) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(from) = from {
            let _ = from.take(KEEP).read_to_end(&mut text);
        }
        let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
    });
    rx
}

pub fn run_claude(
    binary: &Path,
    args: &[String],
    folder: Option<&Path>,
    limit: Duration,
) -> Result<Ran, String> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Claude Code didn't start: {e}"))?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let deadline = Instant::now() + limit;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Claude Code didn't answer in time.".to_string());
            }
            Err(e) => return Err(format!("Claude Code: {e}")),
        }
    };
    Ok(Ran {
        code,
        stdout: out.recv_timeout(DRAIN_WAIT).unwrap_or_default(),
        stderr: err.recv_timeout(DRAIN_WAIT).unwrap_or_default(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginEnd {
    SignedIn,
    Failed(String),
}

pub struct LoginRun<'a> {
    pub binary: &'a Path,
    pub name: &'a str,
    pub folder: Option<&'a Path>,
    pub limit: Duration,
    pub cancel: &'a AtomicBool,
    pub on_url: &'a dyn Fn(&str),
}

const NO_REASON: &str = "Sign-in didn't finish.";

fn reason_of(output: &str) -> String {
    strip_terminal(output)
        .lines()
        .map(str::trim)
        .rev()
        .find(|l| {
            !l.is_empty()
                && !l.contains("://")
                && !l.starts_with("Or paste")
                && !l.starts_with("Waiting")
                && !l.starts_with("Visit")
                && !l.starts_with("Starting")
        })
        .map(|l| l.chars().take(160).collect())
        .unwrap_or_else(|| NO_REASON.to_string())
}

pub fn login(run: &LoginRun) -> LoginEnd {
    let mut command = PtyCommand::new(run.binary);
    command.args(login_argv(run.name));
    command.env_remove("CLAUDECODE");
    command.env_remove("CLAUDE_CODE_ENTRYPOINT");
    if let Some(folder) = run.folder {
        command.cwd(folder);
    }
    let pty = match Pty::spawn(&command) {
        Ok(pty) => pty,
        Err(e) => return LoginEnd::Failed(e.to_string()),
    };
    let deadline = Instant::now() + run.limit;
    let mut seen = String::new();
    let mut opened = false;
    let mut buf = [0u8; 4096];
    loop {
        if run.cancel.load(Ordering::SeqCst) {
            pty.terminate(Duration::from_secs(1));
            return LoginEnd::Failed("Stopped.".to_string());
        }
        match pty.read_timeout(&mut buf, TICK) {
            Ok(ReadOutcome::Data(n)) => {
                if seen.len() < KEEP as usize {
                    seen.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                if !opened {
                    if let Some(url) = login_url(&seen) {
                        opened = true;
                        (run.on_url)(&url);
                    }
                }
            }
            Ok(ReadOutcome::Timeout) => {}
            Ok(ReadOutcome::Closed) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                pty.terminate(Duration::from_secs(1));
                return LoginEnd::Failed(e.to_string());
            }
        }
        match pty.try_wait() {
            Ok(Some(0)) => return LoginEnd::SignedIn,
            Ok(Some(_)) => return LoginEnd::Failed(reason_of(&seen)),
            Ok(None) => {}
            Err(e) => return LoginEnd::Failed(e.to_string()),
        }
        if Instant::now() >= deadline {
            pty.terminate(Duration::from_secs(1));
            return LoginEnd::Failed("Sign-in timed out.".to_string());
        }
    }
}
