use super::conformance::Checked;
use super::Tool;
use crate::delegate::agent_target::{self, AgentCli, MODE_EDITS, MODE_PLAN};
use crate::delegate::target::Job;
use std::path::Path;
use std::time::Duration;

fn job(folder: &Path, write: bool) -> Job {
    Job {
        prompt: "check".into(),
        model: Some("model".into()),
        effort: None,
        folder: folder.to_string_lossy().into_owned(),
        write,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    }
}

fn pair(args: &[String], flag: &str, value: &str) -> bool {
    args.windows(2).any(|w| w[0] == flag && w[1] == value)
}

fn headless(args: &[String]) -> bool {
    args.first().map(String::as_str) == Some(AgentCli::NAME)
        && pair(args, "--endpoint", "conformance")
        && pair(args, "--model", "model")
        && pair(args, "--output-format", "json")
        && args.iter().any(|a| a == "--fail-on-deny")
}

pub fn check(tool: Tool, root: &Path) -> Checked {
    if tool != Tool::Notchling {
        return Checked::NotWritten;
    }
    let read = agent_target::arguments("conformance", &job(root, false));
    let write = agent_target::arguments("conformance", &job(root, true));
    let reply =
        agent_target::reply_of(r#"{"session":"s","text":"ok","usage":{"input":1,"output":2}}"#);
    let refused =
        agent_target::reply_of(r#"{"session":"s","text":"","denied":1,"denials":["Bash(rm)"]}"#);
    let fine = headless(&read)
        && headless(&write)
        && pair(&read, "--mode", MODE_PLAN)
        && pair(&write, "--mode", MODE_EDITS)
        && reply.text == "ok"
        && reply.tokens == Some(3)
        && reply.error.is_none()
        && refused.error.is_some();
    if fine {
        Checked::Passed
    } else {
        Checked::NotWritten
    }
}
