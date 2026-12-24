use super::{flag_of, number_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use crate::sandbox;
use crate::sandbox_rules::RULE_REFUSED;
use serde_json::{json, Value};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_MS: u64 = 120_000;
pub const MAX_MS: u64 = 600_000;
pub const OUTPUT_MAX: usize = 4 * 1024 * 1024;
const DENIAL_TAIL: usize = 4 * 1024;
const TIMED_OUT: &str = "timed out";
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
            upper != "CDPATH" && !HIDDEN_SUFFIXES.iter().any(|s| upper.ends_with(s))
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
    stderr: Option<Arc<Mutex<Vec<u8>>>>,
) -> std::sync::mpsc::Receiver<()> {
    let (done, wait) = channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match source.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Some(stderr) = &stderr {
                        if let Ok(mut bytes) = stderr.lock() {
                            let room = OUTPUT_MAX.saturating_sub(bytes.len());
                            bytes.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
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
    let _ = Command::new("/bin/kill")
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
            description: "Runs a shell command in the working folder. timeout is in milliseconds (default 120000, at most 600000). Unsandboxed commands always ask and are unavailable in Plan mode.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "timeout": {"type": ["integer", "null"], "description": "Milliseconds."},
                    "description": {"type": ["string", "null"], "description": "What the command does, in a few words."},
                    "unsandboxed": {"type": ["boolean", "null"], "description": "Ask for permission to run outside the sandbox."}
                },
                "required": ["command", "timeout", "description", "unsandboxed"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Shell
    }

    fn detail(&self, input: &Value) -> String {
        let command = crate::display::command(text_of(input, "command").unwrap_or_default());
        if flag_of(input, "unsandboxed") {
            format!("{command} [without sandbox]")
        } else {
            command
        }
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
        let profile = ctx
            .shell_profile
            .as_deref()
            .filter(|_| !flag_of(input, "unsandboxed"));
        let mut cmd = sandbox::shell(profile, command);
        cmd.current_dir(&ctx.cwd)
            .env_clear()
            .envs(self.environment())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        cmd.process_group(0);
        if !ctx.session.is_empty() {
            cmd.env("NOTCHLING_AGENT_SESSION", &ctx.session);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return ToolOutput::error(&format!("Couldn't start the command: {e}.")),
        };
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let mut waits = Vec::new();
        let stderr = profile.map(|_| Arc::new(Mutex::new(Vec::new())));
        if let Some(out) = child.stdout.take() {
            waits.push(drain(out, buffer.clone(), None));
        }
        if let Some(err) = child.stderr.take() {
            waits.push(drain(err, buffer.clone(), stderr.clone()));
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
                ended = Some(TIMED_OUT);
            }
            if ended.is_some() {
                kill_group(child.id());
                let _ = child.kill();
                break child.wait().ok();
            }
            std::thread::sleep(Duration::from_millis(10));
        };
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
                if why == TIMED_OUT && profile.is_some() && ctx.offline {
                    text.push_str(if ctx.mode == crate::permission::Mode::Plan {
                        "\n[Commands here have no network. Leave Plan mode before asking to run unsandboxed.]"
                    } else {
                        "\n[Commands here have no network. If this one needs it, set unsandboxed: true to ask the user.]"
                    });
                }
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
                let tail = &bytes[bytes.len().saturating_sub(DENIAL_TAIL)..];
                let denied = |bytes: &[u8]| sandbox::denial(&String::from_utf8_lossy(bytes));
                if stderr.is_some_and(|b| denied(tail) || b.lock().is_ok_and(|b| denied(&b))) {
                    if let Some(rule) = ctx.hidden.named_in(&ctx.cwd, &text) {
                        let note = format!("\n{RULE_REFUSED} what this command tried to reach ({rule}), so the sandbox refused it. It stays off limits: don't run this without the sandbox to get at it, and don't look for another way to it. Go on without it, or tell the user.]");
                        text.push_str(&note);
                    } else if ctx.mode == crate::permission::Mode::Plan {
                        text.push_str("\n[Sandbox denied this command. Leave Plan mode before asking to run unsandboxed.]");
                    } else {
                        text.push_str("\n[Sandbox denied this command. Set unsandboxed: true to ask the user to run it outside the sandbox.]");
                        if !ctx.hidden.is_empty() {
                            text.push_str("\n[If it was a file that a deny rule covers, it stays off limits: don't ask to run without the sandbox for it.]");
                        }
                    }
                }
                ToolOutput::error(text.trim_start_matches('\n'))
            }
            (None, None) => ToolOutput::error("The command's state couldn't be read."),
        }
    }
}
