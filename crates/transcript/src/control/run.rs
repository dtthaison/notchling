use super::kept::{kept_in, Kept};
use super::launcher::{LaunchError, Launcher};
use super::plan::{Expect, Plan, RunStep, Step};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlError {
    Untrusted(String),
    DaemonAuth(String),
    TrustFailed,
    NoTrustPrompt,
    Failed(String),
    TimedOut(String),
    Kept(Kept),
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ControlError::Untrusted(message)
            | ControlError::DaemonAuth(message)
            | ControlError::Failed(message)
            | ControlError::TimedOut(message) => f.write_str(message),
            ControlError::Kept(kept) => write!(f, "Claude Code kept {}. {}", kept.job, kept.why),
            ControlError::TrustFailed | ControlError::NoTrustPrompt => f.write_str(
                "Couldn't trust the folder. Run claude there once and accept its prompt.",
            ),
        }
    }
}

impl std::error::Error for ControlError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub job_id: Option<String>,
    pub ignored_failures: Vec<String>,
}

pub fn is_untrusted(message: &str) -> bool {
    message.contains("not trusted")
}

pub fn is_daemon_auth(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("control key") && has_word(message, "EAUTH")
}

fn has_word(text: &str, word: &str) -> bool {
    let word_char = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(word_char) && !after.is_some_and(word_char)
    })
}

pub fn job_id_in_launch_output(text: &str) -> Option<String> {
    for line in text.split('\n').filter(|l| !l.is_empty()) {
        let parts: Vec<&str> = line.split(" · ").collect();
        if parts.len() < 2 {
            continue;
        }
        if let Some(id) = parts[1].split_whitespace().next() {
            if id.chars().count() == 8 && id.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(id.to_string());
            }
        }
    }
    None
}

pub fn execute(
    plan: &Plan,
    launcher: &dyn Launcher,
    pause: &dyn Fn(u64),
) -> Result<Report, ControlError> {
    let mut report = Report::default();
    let mut deferred: Option<ControlError> = None;
    for step in &plan.steps {
        match step {
            Step::Run(run) => match run_step(run, launcher) {
                Ok(job) => {
                    report.job_id = job.or(report.job_id.take());
                    if run.pause_after_ms > 0 {
                        pause(run.pause_after_ms);
                    }
                }
                Err(error) if run.required && run.keep_going => {
                    deferred.get_or_insert(error);
                }
                Err(error) if run.required => return Err(error),
                Err(error) => report.ignored_failures.push(error.to_string()),
            },
            Step::Pty(script) => match launcher.run_pty(script) {
                Ok(true) => {}
                Ok(false) => return Err(ControlError::NoTrustPrompt),
                Err(_) => return Err(ControlError::TrustFailed),
            },
        }
    }
    match deferred {
        Some(error) => Err(error),
        None => Ok(report),
    }
}

fn run_step(run: &RunStep, launcher: &dyn Launcher) -> Result<Option<String>, ControlError> {
    let program = run.command.argv.get(1).map_or("", String::as_str);
    let out = launcher
        .run(&run.command, Duration::from_secs(run.timeout_secs))
        .map_err(|e| match e {
            LaunchError::Timeout(_) => ControlError::TimedOut(format!(
                "claude {program} didn't finish in {} s.",
                run.timeout_secs
            )),
            other => ControlError::Failed(other.to_string()),
        })?;
    let combined = out.combined();
    let text = combined.trim();
    if program == "rm" {
        if let Some(kept) = kept_in(text) {
            return Err(ControlError::Kept(kept));
        }
    }
    match run.expect {
        Expect::ExitZero if out.code == 0 => Ok(None),
        Expect::ExitZero if text.is_empty() => Err(ControlError::Failed(format!(
            "claude {program} exited with code {}.",
            out.code
        ))),
        Expect::ExitZero if is_daemon_auth(text) => Err(ControlError::DaemonAuth(text.to_string())),
        Expect::ExitZero => Err(ControlError::Failed(text.to_string())),
        Expect::JobId => match job_id_in_launch_output(&combined) {
            Some(id) => Ok(Some(id)),
            None if is_untrusted(&combined) => Err(ControlError::Untrusted(text.to_string())),
            None if is_daemon_auth(&combined) => Err(ControlError::DaemonAuth(text.to_string())),
            None if text.is_empty() => Err(ControlError::Failed(format!(
                "claude --bg exited with code {}.",
                out.code
            ))),
            None => Err(ControlError::Failed(text.to_string())),
        },
    }
}
