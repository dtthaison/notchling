use super::{flag_of, number_of, text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use crate::sandbox;
use notchling_locale::delegate;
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
const SECONDS_UNDER: u64 = 1000;
pub const OUTPUT_MAX: usize = 4 * 1024 * 1024;
const DENIAL_TAIL: usize = 4 * 1024;
const TIMED_OUT: &str = "timed out";
const USE_NETWORK: &str =
    "\n[Commands here have no network. If this one needs only that, set network: true.]";
const NO_NETWORK_SIGNS: &[&str] = &[
    "could not resolve",
    "couldn't resolve",
    "name resolution",
    "nodename nor servname",
    "name or service not known",
    "getaddrinfo",
    "failed to connect",
    "couldn't connect",
    "could not connect",
    "cannot connect",
    "network is unreachable",
];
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
    let session_vars = notchling_engine::contract::caller::variables();
    vars.into_iter()
        .filter(|(name, _)| {
            let upper = name.to_uppercase();
            upper != "CDPATH"
                && !HIDDEN_SUFFIXES.iter().any(|s| upper.ends_with(s))
                && !session_vars.contains(&name.as_str())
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

pub(crate) fn network_mark() -> String {
    format!(" [{}]", delegate::agent_network_mark())
}

pub(crate) fn wants_network(input: &Value) -> bool {
    flag_of(input, "network") && !flag_of(input, "unsandboxed")
}

fn lacks_network(output: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(output).to_lowercase();
    NO_NETWORK_SIGNS.iter().any(|sign| lower.contains(sign))
}

fn limit_of(input: &Value) -> Duration {
    let ms = match number_of(input, "timeout") {
        None | Some(0) => DEFAULT_MS,
        Some(seconds) if seconds < SECONDS_UNDER => seconds * 1000,
        Some(ms) => ms,
    };
    Duration::from_millis(ms.min(MAX_MS))
}

fn span(limit: Duration) -> String {
    let ms = limit.as_millis();
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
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
            description: "Runs a shell command in the working folder. timeout is in milliseconds (default 120000, at most 600000); a value under 1000 is read as seconds. When a command needs only the network, set network: true; don't use unsandboxed for that. Unsandboxed commands always ask. Neither is available in Plan mode.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
                    "timeout": {"type": ["integer", "null"], "description": "Milliseconds; under 1000 is read as seconds."},
                    "description": {"type": ["string", "null"], "description": "What the command does, in a few words."},
                    "network": {"type": ["boolean", "null"], "description": "Run this one call in the sandbox with the network on. For a command that needs only the network; files stay limited as in the sandbox. Try it before unsandboxed."},
                    "unsandboxed": {"type": ["boolean", "null"], "description": "Ask for permission to run outside the sandbox. In the sandbox a command can read and write files in the project and in /tmp, so leave this off until the sandbox has stopped the command, and use it only when the command needs more than the network."}
                },
                "required": ["command", "timeout", "description", "network", "unsandboxed"],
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
        } else if wants_network(input) {
            format!("{command}{}", network_mark())
        } else {
            command
        }
    }

    fn grant(&self, input: &Value) -> String {
        let command = text_of(input, "command").unwrap_or_default();
        if wants_network(input) {
            format!("Bash with network:{command}")
        } else {
            format!("Bash:{command}")
        }
    }

    fn run(&self, input: &Value, ctx: &ToolContext) -> ToolOutput {
        let Some(command) = text_of(input, "command").filter(|c| !c.trim().is_empty()) else {
            return ToolOutput::error("Bash needs a command.");
        };
        let limit = limit_of(input);
        let own = ctx
            .shell_profile
            .as_deref()
            .filter(|_| !flag_of(input, "unsandboxed"));
        let networked = own
            .and(ctx.network_profile.as_deref())
            .filter(|_| ctx.offline && wants_network(input));
        let profile = networked.or(own);
        let offline = profile.is_some() && ctx.offline && networked.is_none();
        let plan = ctx.mode == crate::permission::Mode::Plan;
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
            cmd.env(crate::trust::SESSION_ENV, &ctx.session);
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
                let had = if why == TIMED_OUT {
                    format!(" (limit: {})", span(limit))
                } else {
                    String::new()
                };
                text.push_str(&format!(
                    "\n[{why} after {} ms{had}; the command was stopped]",
                    started.elapsed().as_millis()
                ));
                if why == TIMED_OUT && offline {
                    text.push_str(if plan {
                        "\n[Commands here have no network. Leave Plan mode before asking for it.]"
                    } else {
                        USE_NETWORK
                    });
                }
                ToolOutput::error(text.trim_start_matches('\n'))
            }
            (None, Some(s)) if s.success() => {
                if profile.is_some() {
                    let note = ctx.hidden.rule_note(&ctx.cwd, command, &text);
                    text.push_str(&note);
                }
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
                    let note = ctx.hidden.note(&ctx.cwd, command, &text, plan);
                    text.push_str(&note);
                }
                if offline && !plan && lacks_network(tail) {
                    text.push_str(USE_NETWORK);
                }
                ToolOutput::error(text.trim_start_matches('\n'))
            }
            (None, None) => ToolOutput::error("The command's state couldn't be read."),
        }
    }
}
