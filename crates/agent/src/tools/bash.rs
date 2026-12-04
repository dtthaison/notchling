use super::{number_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_MS: u64 = 120_000;
pub const MAX_MS: u64 = 600_000;
pub const OUTPUT_MAX: usize = 4 * 1024 * 1024;
const HIDDEN_SUFFIXES: [&str; 7] = [
    "_TOKEN",
    "_URL",
    "_KEY",
    "_SECRET",
    "_PASSWORD",
    "_USERNAME",
    "_CREDENTIALS",
];

pub struct Bash {
    env: Option<Vec<(String, String)>>,
}

impl Default for Bash {
    fn default() -> Bash {
        Bash::new()
    }
}

pub fn scrubbed<I: IntoIterator<Item = (String, String)>>(vars: I) -> Vec<(String, String)> {
    vars.into_iter()
        .filter(|(name, _)| {
            let upper = name.to_uppercase();
            !HIDDEN_SUFFIXES.iter().any(|s| upper.ends_with(s))
        })
        .collect()
}

impl Bash {
    pub fn new() -> Bash {
        Bash { env: None }
    }

    pub fn with_env(env: Vec<(String, String)>) -> Bash {
        Bash { env: Some(env) }
    }

    fn environment(&self) -> Vec<(String, String)> {
        match &self.env {
            Some(env) => scrubbed(env.clone()),
            None => scrubbed(std::env::vars()),
        }
    }
}

fn drain<R: Read + Send + 'static>(
    mut source: R,
    sink: Arc<Mutex<Vec<u8>>>,
) -> std::sync::mpsc::Receiver<()> {
    let (done, wait) = channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match source.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut buf) = sink.lock() {
                        let room = OUTPUT_MAX.saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
        }
        let _ = done.send(());
    });
    wait
}

fn kill_group(pid: u32) {
    let _ = Command::new("kill")
        .arg("-KILL")
        .arg("--")
        .arg(format!("-{pid}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

impl Tool for Bash {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Bash".into(),
            description: "Runs a shell command in the working folder. timeout is in milliseconds (default 120000, at most 600000). Always asks the user first.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "timeout": {"type": ["integer", "null"], "description": "Milliseconds."},
                    "description": {"type": ["string", "null"], "description": "What the command does, in a few words."}
                },
                "required": ["command", "timeout", "description"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Shell
    }

    fn detail(&self, input: &Value) -> String {
        let command = text_of(input, "command").unwrap_or_default();
        let first = command.lines().next().unwrap_or_default();
        let mut shown: String = first.chars().take(200).collect();
        if shown.len() < command.len() {
            shown.push_str(" ...");
        }
        shown
    }

    fn grant(&self, input: &Value) -> String {
        format!("Bash:{}", text_of(input, "command").unwrap_or_default())
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let Some(command) = text_of(input, "command").filter(|c| !c.trim().is_empty()) else {
            return ToolOutput::error("Bash needs a command.");
        };
        let limit = Duration::from_millis(
            number_of(input, "timeout")
                .unwrap_or(DEFAULT_MS)
                .clamp(1, MAX_MS),
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c")
            .arg(command)
            .current_dir(&ctx.cwd)
            .env_clear()
            .envs(self.environment())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        if !ctx.session.is_empty() {
            cmd.env("NOTCHLING_AGENT_SESSION", &ctx.session);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return ToolOutput::error(&format!("Couldn't start the command: {e}.")),
        };
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let mut waits = Vec::new();
        if let Some(out) = child.stdout.take() {
            waits.push(drain(out, buffer.clone()));
        }
        if let Some(err) = child.stderr.take() {
            waits.push(drain(err, buffer.clone()));
        }
        let started = Instant::now();
        let mut ended: Option<&str> = None;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            if ctx.cancel.load(Ordering::SeqCst) {
                ended = Some("interrupted");
            } else if started.elapsed() >= limit {
                ended = Some("timed out");
            }
            if ended.is_some() {
                kill_group(child.id());
                let _ = child.kill();
                break child.wait().ok();
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if ended.is_some() {
            kill_group(child.id());
        }
        let grace = Instant::now() + Duration::from_millis(1500);
        for wait in waits {
            let left = grace.saturating_duration_since(Instant::now());
            let _ = wait.recv_timeout(left);
        }
        let bytes = buffer.lock().map(|b| b.clone()).unwrap_or_default();
        let mut text = String::from_utf8_lossy(&bytes).to_string();
        if bytes.len() >= OUTPUT_MAX {
            text.push_str("\n[output stopped at 4 MiB]");
        }
        match (ended, status) {
            (Some(why), _) => {
                text.push_str(&format!(
                    "\n[{why} after {} ms; the command was stopped]",
                    started.elapsed().as_millis()
                ));
                ToolOutput::error(text.trim_start_matches('\n'))
            }
            (None, Some(s)) if s.success() => {
                if text.is_empty() {
                    ToolOutput::ok("[no output]")
                } else {
                    ToolOutput::ok(&text)
                }
            }
            (None, Some(s)) => {
                let code = s.code().map_or("a signal".to_string(), |c| c.to_string());
                text.push_str(&format!("\n[exit {code}]"));
                ToolOutput::error(text.trim_start_matches('\n'))
            }
            (None, None) => ToolOutput::error("The command's state couldn't be read."),
        }
    }
}
