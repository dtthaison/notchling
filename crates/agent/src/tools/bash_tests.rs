#![cfg(unix)]
use super::bash::{scrubbed, Bash};
use super::{Tool, ToolContext};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn ctx() -> (tempfile::TempDir, ToolContext) {
    let dir = tempfile::tempdir().unwrap();
    let c = ToolContext::new(
        dir.path().canonicalize().unwrap(),
        Arc::new(AtomicBool::new(false)),
    );
    (dir, c)
}

fn bash() -> Bash {
    Bash::with_env(vec![("PATH".into(), "/usr/bin:/bin".into())])
}

fn run(b: &Bash, c: &ToolContext, command: &str, timeout: Option<u64>) -> super::ToolOutput {
    b.run(
        &json!({"command": command, "timeout": timeout, "description": null}),
        c,
    )
}

#[test]
fn it_runs_in_the_folder_and_returns_output() {
    let (_d, c) = ctx();
    std::fs::write(c.cwd.join("here.txt"), "x").unwrap();
    let out = run(&bash(), &c, "ls; echo err 1>&2", Some(10_000));
    assert!(!out.is_error);
    assert!(out.content.contains("here.txt") && out.content.contains("err"));
    assert_eq!(run(&bash(), &c, "true", None).content, "[no output]");
}

#[test]
fn a_failing_command_is_an_error_with_its_exit_code() {
    let (_d, c) = ctx();
    let out = run(&bash(), &c, "echo no; exit 3", None);
    assert!(out.is_error);
    assert_eq!(out.content, "no\n\n[exit 3]");
}

#[test]
fn the_key_and_other_secrets_are_not_in_its_environment() {
    let (_d, c) = ctx();
    let b = Bash::with_env(vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("LOCAL_QWEN_TOKEN".into(), "sk-secret-value".into()),
        ("LOCAL_QWEN_URL".into(), "https://gpu.example.com".into()),
        ("SOME_API_KEY".into(), "k".into()),
        ("PLAIN".into(), "visible".into()),
    ]);
    let out = run(&b, &c, "env", None);
    assert!(out.content.contains("PLAIN=visible"));
    assert!(!out.content.contains("sk-secret-value"));
    assert!(!out.content.contains("LOCAL_QWEN"));
    assert!(!out.content.contains("SOME_API_KEY"));
}

#[test]
fn scrubbed_drops_secret_looking_names_and_what_moves_cd() {
    let kept = scrubbed(vec![
        ("HOME".to_string(), "/h".to_string()),
        ("gh_token".to_string(), "t".to_string()),
        ("MY_PASSWORD".to_string(), "p".to_string()),
        ("KEYBOARD".to_string(), "k".to_string()),
        ("CDPATH".to_string(), "/elsewhere".to_string()),
    ]);
    let names: Vec<&str> = kept.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["HOME", "KEYBOARD"]);
}

#[test]
fn the_session_id_is_passed_on() {
    let (_d, mut c) = ctx();
    c.session = "abc123".into();
    assert_eq!(
        run(&bash(), &c, "echo $NOTCHLING_AGENT_SESSION", None).content,
        "abc123\n"
    );
}

#[test]
fn outer_tools_session_variables_are_dropped() {
    let (_d, mut c) = ctx();
    c.session = "agent-1".into();
    let b = Bash::with_env(vec![
        ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
        ("CLAUDE_CODE_SESSION_ID".into(), "claude-1".into()),
        ("CODEX_THREAD_ID".into(), "codex-1".into()),
        ("NOTCHLING_SESSION".into(), "agy-1".into()),
        ("NOTCHLING_AGENT_SESSION".into(), "old-agent".into()),
    ]);
    let out = run(
        &b,
        &c,
        "echo \"[$CLAUDE_CODE_SESSION_ID][$CODEX_THREAD_ID][$NOTCHLING_SESSION][$NOTCHLING_AGENT_SESSION]\"",
        None,
    );
    assert_eq!(out.content, "[][][][agent-1]\n");
    c.session.clear();
    let out_empty = run(&b, &c, "echo \"[$NOTCHLING_AGENT_SESSION]\"", None);
    assert_eq!(out_empty.content, "[]\n");
}

#[test]
fn a_timeout_kills_the_command_and_its_children() {
    let (_d, c) = ctx();
    let started = Instant::now();
    let out = run(&bash(), &c, "echo start; sleep 30 & sleep 30", Some(1));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert!(out.is_error);
    assert!(out.content.contains("start") && out.content.contains("timed out"));
}

#[test]
fn a_timeout_under_a_thousand_is_read_as_seconds() {
    let (_d, c) = ctx();
    for timeout in [Some(10), Some(999), Some(0), None] {
        let out = run(&bash(), &c, "sleep 1.2; echo done", timeout);
        assert!(!out.is_error, "{timeout:?}: {}", out.content);
        assert_eq!(out.content, "done\n");
    }
}

#[test]
fn a_small_model_is_told_the_timeouts_unit() {
    let registry = super::Registry::standard();
    let specs = crate::tool_profile::ToolProfile::Small.specs(&registry, false);
    let bash = specs.iter().find(|spec| spec.name == "Bash").unwrap();
    assert!(
        bash.description.contains("timeout is in milliseconds")
            && bash.description.contains("under 1000 is read as seconds"),
        "{}",
        bash.description
    );
}

#[test]
fn a_command_that_runs_out_says_the_limit_it_had() {
    let (_d, c) = ctx();
    for (timeout, limit) in [
        (1, "(limit: 1 s)"),
        (1000, "(limit: 1 s)"),
        (1500, "(limit: 1500 ms)"),
    ] {
        let out = run(&bash(), &c, "sleep 30", Some(timeout));
        assert!(out.is_error);
        assert!(out.content.contains(limit), "{timeout}: {}", out.content);
    }
}

#[test]
fn cancel_stops_it() {
    let (_d, c) = ctx();
    let flag = c.cancel.clone();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let out = run(&bash(), &c, "sleep 30", Some(60_000));
    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(out.is_error && out.content.contains("interrupted"));
}

#[test]
fn an_empty_command_is_refused() {
    let (_d, c) = ctx();
    assert!(run(&bash(), &c, "  ", None).is_error);
}
