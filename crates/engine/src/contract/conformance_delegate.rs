use super::caller::{self, Caller};
use super::conformance::Checked;
use super::flows::delegate_jobs;
use super::subagents::SessionRef;
use super::{Capability, Registry, Tool};
use crate::delegate::agent_target::{self, AgentCli, MODE_EDITS, MODE_PLAN};
use crate::delegate::target::Job;
use std::path::Path;
use std::sync::Arc;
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

pub fn headless_failures(args: &[String]) -> Vec<&'static str> {
    let wanted: [(&'static str, bool); 5] = [
        (
            "runs notchling agent",
            args.first().map(String::as_str) == Some(AgentCli::NAME),
        ),
        (
            "names the endpoint",
            pair(args, "--endpoint", "conformance"),
        ),
        ("names the model", pair(args, "--model", "model")),
        (
            "asks for a JSON result",
            pair(args, "--output-format", "json"),
        ),
        (
            "fails on a denied step",
            args.iter().any(|a| a == "--fail-on-deny"),
        ),
    ];
    wanted
        .into_iter()
        .filter(|(_, held)| !held)
        .map(|(what, _)| what)
        .collect()
}

pub fn check(tool: Tool, root: &Path) -> Checked {
    if tool != Tool::Notchling {
        return Checked::NotWritten;
    }
    let read = agent_target::arguments("conformance", &job(root, false));
    let write = agent_target::arguments("conformance", &job(root, true));
    assert_eq!(
        headless_failures(&read),
        Vec::<&str>::new(),
        "read-only: {read:?}"
    );
    assert_eq!(
        headless_failures(&write),
        Vec::<&str>::new(),
        "write: {write:?}"
    );
    assert!(pair(&read, "--mode", MODE_PLAN), "{read:?}");
    assert!(pair(&write, "--mode", MODE_EDITS), "{write:?}");
    let reply =
        agent_target::reply_of(r#"{"session":"s","text":"ok","usage":{"input":1,"output":2}}"#);
    assert_eq!(reply.text, "ok");
    assert_eq!(reply.tokens, Some(3));
    assert_eq!(reply.error, None);
    let refused =
        agent_target::reply_of(r#"{"session":"s","text":"","denied":1,"denials":["Bash(rm)"]}"#);
    assert!(refused.error.is_some(), "a denial must fail the job");
    Checked::Passed
}

pub fn caller(registry: &Registry, tool: Tool) -> Checked {
    let Some(name) = caller::variable(tool) else {
        return Checked::NotWritten;
    };
    let line = registry.support(tool, Capability::DelegateCaller).line();
    assert!(line.contains(name), "{} names {name}: {line}", tool.name());
    let session = "conformance-session";
    let alone = |key: &str| (key == name).then(|| format!(" {session} "));
    assert_eq!(
        caller::from_env(&alone),
        Some(Caller {
            tool,
            session: session.into(),
        }),
        "{}",
        tool.name()
    );
    assert_eq!(
        caller::parent_session(&alone, &|| Some("process-tree".into())).as_deref(),
        Some(session),
        "{}: the variable wins over the process tree",
        tool.name()
    );
    let id = format!("{}:{session}", tool.name());
    let top = SessionRef {
        id: id.clone(),
        tool,
        transcript: None,
        name: String::new(),
        finished: Arc::default(),
        session: id,
    };
    assert!(
        delegate_jobs::parents_of(&top).iter().any(|p| p == session),
        "{}: a job recorded under {session} lists under {}",
        tool.name(),
        top.id
    );
    Checked::Passed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_with_a_variable_passes_and_others_are_not_written() {
        let registry = Registry::standard();
        assert_eq!(caller(&registry, Tool::Claude), Checked::Passed);
        assert_eq!(caller(&registry, Tool::Codex), Checked::Passed);
        assert_eq!(caller(&registry, Tool::Antigravity), Checked::Passed);
        assert_eq!(caller(&registry, Tool::Notchling), Checked::NotWritten);
    }

    #[test]
    fn a_dropped_fail_on_deny_is_a_failure() {
        let args: Vec<String> = [
            "agent",
            "/w",
            "-p",
            "x",
            "--endpoint",
            "conformance",
            "--model",
            "model",
            "--output-format",
            "json",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(headless_failures(&args), vec!["fails on a denied step"]);
    }

    #[test]
    fn the_notchling_agent_passes() {
        let root = std::env::temp_dir();
        assert_eq!(check(Tool::Notchling, &root), Checked::Passed);
    }
}
