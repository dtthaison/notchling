use super::*;
use crate::delegate::deps::ClaudeTarget;
use crate::delegate::test_support::rig;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::FakeRun;
use std::path::PathBuf;

const INIT: &str =
    r#"{"type":"system","subtype":"init","session_id":"5f1c-session","model":"claude-opus-9"}"#;
const SAID: &str = r#"{"type":"assistant","session_id":"5f1c-session","message":{"content":[{"type":"text","text":"Looking."}]}}"#;
const RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"5f1c-session","result":"Line 3 looks off.","total_cost_usd":0.0421,"usage":{"input_tokens":800,"cache_read_input_tokens":4000,"output_tokens":100}}"#;

fn contains(args: &[String], pair: &[&str]) -> bool {
    args.windows(pair.len())
        .any(|w| w.iter().zip(pair).all(|(a, b)| a == b))
}

fn target(dir: Option<&str>) -> ClaudeTarget {
    ClaudeTarget {
        account: "acct-1".into(),
        email: "b@example.com".into(),
        config_dir: dir.map(String::from),
        job: "job-1".into(),
    }
}

#[test]
fn a_recorded_result_gives_the_reply_session_tokens_and_cost() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.claude
        .push(FakeRun::ok(&[INIT, "not json", SAID, RESULT]));
    let outcome = run(&rig.options(Tool::Claude, "review this"), &rig.deps);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.exit_code(), 0);
    assert_eq!(outcome.reply, "Line 3 looks off.");
    assert_eq!(outcome.session.as_deref(), Some("5f1c-session"));
    assert_eq!(outcome.model.as_deref(), Some("claude-opus-9"));
    assert_eq!(outcome.tokens, Some(900));
    assert_eq!(outcome.cost_usd, Some(0.0421));
    assert_eq!(outcome.account.as_deref(), Some("b@example.com"));
}

#[test]
fn a_read_only_job_runs_in_plan_mode_with_the_accounts_config_folder() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    let mut options = rig.options(Tool::Claude, "review this");
    options.model = Some("opus".into());
    options.effort = Some("high".into());
    run(&options, &rig.deps);
    let spec = rig.claude.specs().remove(0);
    assert_eq!(spec.program, PathBuf::from("/fake/claude"));
    assert_eq!(spec.cwd, options.folder);
    assert_eq!(spec.args[0], "-p");
    assert!(contains(&spec.args, &["--output-format", "stream-json"]));
    assert!(contains(&spec.args, &["--model", "opus"]));
    assert!(contains(&spec.args, &["--effort", "high"]));
    assert!(contains(&spec.args, &["--permission-mode", "plan"]));
    assert!(contains(&spec.args, &["--", "review this"]));
    assert!(spec.env.contains(&(
        "CLAUDE_CONFIG_DIR".to_string(),
        Some("/lanes/b".to_string())
    )));
    assert!(spec
        .env
        .contains(&("CLAUDE_CODE_SESSION_ID".to_string(), None)));
    assert!(spec.env.contains(&(
        "NOTCHLING_DELEGATE_DEPTH".to_string(),
        Some("1".to_string())
    )));
}

#[test]
fn write_accepts_edits_and_the_main_account_uses_no_config_folder() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    let mut options = rig.options(Tool::Claude, "change it");
    options.write = true;
    options.session = Some("old-session".into());
    run(&options, &rig.deps);
    let spec = rig.claude.specs().remove(0);
    assert!(contains(&spec.args, &["--permission-mode", "acceptEdits"]));
    assert!(contains(&spec.args, &["--resume", "old-session"]));
    assert!(spec.env.contains(&("CLAUDE_CONFIG_DIR".to_string(), None)));
}

#[test]
fn a_failed_result_is_the_error_and_the_reply_stays() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    let failed = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s","result":"Credit balance is too low"}"#;
    rig.claude.push(FakeRun::ok(&[failed]).exiting(1));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some("Credit balance is too low"));
    assert_eq!(outcome.exit_code(), 1);
}

#[test]
fn a_bad_exit_without_a_result_names_the_code() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.claude.push(FakeRun::ok(&[]).exiting(3));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(
        outcome.error.as_deref(),
        Some("Claude Code exited with code 3.")
    );
}

#[test]
fn nothing_runs_without_an_account_a_binary_or_a_known_effort() {
    let mut rig = rig(AcpFake::new());
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(NO_ACCOUNT));
    rig.deps.claude_target = Some(target(None));
    rig.deps.claude_binary = None;
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(NO_BINARY));
    rig.deps.claude_binary = Some(PathBuf::from("/fake/claude"));
    let mut options = rig.options(Tool::Claude, "x");
    options.effort = Some("turbo".into());
    let outcome = run(&options, &rig.deps);
    assert_eq!(
        outcome.error.as_deref(),
        Some("--effort turbo isn't a level Claude Code takes.")
    );
    rig.deps.tools_off = true;
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(HAS_SHELL));
    assert!(rig.claude.specs().is_empty());
}

#[cfg(unix)]
#[test]
fn the_binary_is_found_in_the_usual_places_then_on_the_path() {
    let home = PathBuf::from("/home/me");
    let found = find_binary(&home, "/x/bin:/y/bin", |p| p == Path::new("/y/bin/claude"));
    assert_eq!(found, Some(PathBuf::from("/y/bin/claude")));
    let local = find_binary(&home, "/y/bin", |p| {
        p == Path::new("/home/me/.local/bin/claude")
    });
    assert_eq!(local, Some(PathBuf::from("/home/me/.local/bin/claude")));
    assert_eq!(find_binary(&home, "relative:/y", |_| false), None);
}

#[test]
fn the_spawned_environment_drops_every_other_login_and_session_variable() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    run(&rig.options(Tool::Claude, "x"), &rig.deps);
    let spec = rig.claude.specs().remove(0);
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "AWS_BEARER_TOKEN_BEDROCK",
        "ANTHROPIC_FOUNDRY_API_KEY",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
    ] {
        assert!(
            spec.env.contains(&(name.to_string(), None)),
            "{name} is still passed on"
        );
    }
    assert!(spec.own_group);
}

#[test]
fn any_session_variable_of_claude_code_present_in_the_parent_is_dropped_too() {
    let rig = rig(AcpFake::new());
    let options = rig.options(Tool::Claude, "x");
    let present = [
        "CLAUDE_CODE_PARENT_SESSION_X",
        "CLAUDE_CODE_FLAG",
        "PATH",
        "HOME",
    ]
    .map(String::from);
    let spec = spec_with(&options, &rig.deps, PathBuf::from("/fake/claude"), present);
    assert!(spec
        .env
        .contains(&("CLAUDE_CODE_PARENT_SESSION_X".to_string(), None)));
    assert!(!spec.env.iter().any(|(k, _)| k == "CLAUDE_CODE_FLAG"));
    assert!(!spec.env.contains(&("PATH".to_string(), None)));
}

#[cfg(unix)]
#[test]
fn the_child_pid_is_reported_before_the_job_reads_its_output() {
    use std::sync::Mutex;
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.deps.claude = std::sync::Arc::new(crate::delegate::test_support::ShScript {
        script: format!("echo '{RESULT}'"),
    });
    let seen: std::sync::Arc<Mutex<Vec<u32>>> = Default::default();
    let log = seen.clone();
    rig.deps.claude_started = Some(std::sync::Arc::new(move |_t: &ClaudeTarget, pid| {
        log.lock().unwrap().push(pid);
        true
    }));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error, None);
    let pids = seen.lock().unwrap().clone();
    assert_eq!(pids.len(), 1);
    assert!(pids[0] > 0);
}

#[cfg(unix)]
#[test]
fn a_child_the_daemon_could_not_record_is_stopped_and_reported_done() {
    use std::sync::atomic::AtomicUsize;
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.deps.claude = std::sync::Arc::new(crate::delegate::test_support::ShScript {
        script: format!("sleep 30; echo '{RESULT}'"),
    });
    rig.deps.claude_started = Some(std::sync::Arc::new(|_t: &ClaudeTarget, _pid| false));
    let done = std::sync::Arc::new(AtomicUsize::new(0));
    let count = done.clone();
    rig.deps.claude_done = Some(std::sync::Arc::new(
        move |_t: &ClaudeTarget, _o: &Outcome| {
            count.fetch_add(1, Ordering::SeqCst);
        },
    ));
    let begun = Instant::now();
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert!(begun.elapsed() < Duration::from_secs(20));
    assert_eq!(outcome.error.as_deref(), Some(NOT_TRACKED));
    assert_eq!(outcome.reply, "");
    assert_eq!(done.load(Ordering::SeqCst), 1);
}

#[test]
fn the_child_carries_its_job_id() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    run(&rig.options(Tool::Claude, "x"), &rig.deps);
    let spec = rig.claude.specs().remove(0);
    assert!(spec
        .env
        .contains(&(JOB_VARIABLE.to_string(), Some("job-1".to_string()))));
}

struct Stuck;

impl ToolProcess for Stuck {
    fn next(&self) -> Next {
        std::thread::sleep(Duration::from_secs(3600));
        Next::Exited(ExitInfo {
            code: None,
            signaled: true,
        })
    }
    fn interrupt(&self) {}
    fn pid(&self) -> Option<u32> {
        Some(4242)
    }
}

struct SpawnsStuck;

impl crate::tools::codex::process::ToolSpawner for SpawnsStuck {
    fn spawn(
        &self,
        _spec: &TurnSpec,
    ) -> Result<Arc<dyn ToolProcess>, crate::tools::codex::process::SpawnError> {
        Ok(Arc::new(Stuck))
    }
}

#[test]
fn an_unrecorded_child_that_will_not_exit_does_not_hold_the_job() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.deps.claude = Arc::new(SpawnsStuck);
    rig.deps.claude_started = Some(Arc::new(|_t: &ClaudeTarget, _pid| false));
    let begun = Instant::now();
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert!(begun.elapsed() < Duration::from_secs(5));
    assert_eq!(outcome.error.as_deref(), Some(NOT_TRACKED));
}
