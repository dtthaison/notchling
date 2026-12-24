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
        reason: None,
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
    let prompt = format!("review this\n\n{NOTE_READ_ONLY}");
    assert_eq!(spec.stdin.as_deref(), Some(prompt.as_str()));
    assert!(!spec.args.iter().any(|a| a.contains("review this")));
    assert!(!spec.args.contains(&"--".to_string()));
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
fn a_long_job_is_told_its_deadline_before_the_footer() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    let mut options = rig.options(Tool::Claude, "review this");
    options.timeout = Duration::from_secs(1800);
    run(&options, &rig.deps);
    let spec = rig.claude.specs().remove(0);
    let prompt = spec.stdin.as_deref().unwrap();
    assert!(prompt.starts_with("review this\n\nNotchling deadline:"));
    assert!(prompt.ends_with(NOTE_READ_ONLY));
    assert!(prompt.contains("write a handoff as your final reply"));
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
        "CODEX_THREAD_ID",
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
fn a_job_that_ended_well_during_a_slow_start_report_is_not_timed_out() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    rig.deps.claude = std::sync::Arc::new(crate::delegate::test_support::ShScript {
        script: format!("echo '{RESULT}'"),
    });
    rig.deps.claude_started = Some(std::sync::Arc::new(|_t: &ClaudeTarget, _pid| {
        std::thread::sleep(Duration::from_millis(1500));
        true
    }));
    let mut options = rig.options(Tool::Claude, "x");
    options.timeout = Duration::from_secs(1);
    let outcome = run(&options, &rig.deps);
    assert!(!outcome.timed_out);
    assert_eq!(outcome.error, None);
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
fn an_error_read_only_from_stderr_says_so() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(Some("/lanes/b")));
    let line = "Error: not logged in";
    rig.claude.push(FakeRun {
        lines: vec![(Stream::Err, line.to_string())],
        exit: ExitInfo {
            code: Some(1),
            signaled: false,
        },
        ..FakeRun::ok(&[])
    });
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(line));
    assert!(outcome.stderr_only);

    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert!(!outcome.stderr_only);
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

fn asks(id: &str, name: &str, input: &str) -> String {
    format!(
        r#"{{"type":"assistant","session_id":"5f1c-session","message":{{"content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{input}}}]}}}}"#
    )
}

fn answers_refused(id: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"{id}","is_error":true,"content":"Claude requested permissions to use Bash, but you haven't granted it yet."}}]}}}}"#
    )
}

fn last_prompt(options: &super::Options) -> String {
    prompt_of(options)
}

#[test]
fn the_prompt_ends_with_a_note_for_each_mode() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Claude, "change it");
    assert_eq!(
        last_prompt(&options),
        format!("change it\n\n{NOTE_READ_ONLY}")
    );
    options.write = true;
    assert_eq!(
        last_prompt(&options),
        format!("change it\n\n{NOTE_NO_COMMANDS}")
    );
    options.commands = vec!["cargo".into(), "rg".into(), "git status".into()];
    assert_eq!(
        last_prompt(&options),
        format!(
            "change it\n\nNotchling note: you may read and edit files, and run only these commands: cargo, rg, git status. Any other command is refused; leave it to the caller. {}",
            builder_checks::note(&[])
        )
    );
}

#[test]
fn the_footer_with_commands_names_the_fast_checks_and_forbids_stash_commit_and_push() {
    let text = note_with_commands(
        &["cargo fmt".to_string(), "git diff".to_string()],
        &["cargo fmt --all --check".to_string()],
        None,
    );
    assert!(text.starts_with(
        "Notchling note: you may read and edit files, and run only these commands: cargo fmt, git diff."
    ));
    assert!(text.contains("cargo fmt --all --check"));
    assert!(text.contains("one build or test command at a time"));
    assert!(text.ends_with("Never git stash, commit or push."));
}

#[test]
fn a_writing_job_drops_the_callers_cargo_target_folder() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Claude, "x");
    let unset = (CARGO_TARGET_DIR.to_string(), None);
    let read = spec_with(
        &options,
        &rig.deps,
        PathBuf::from("/bin/claude"),
        Vec::new(),
    );
    assert!(!read.env.contains(&unset));
    options.write = true;
    let write = spec_with(
        &options,
        &rig.deps,
        PathBuf::from("/bin/claude"),
        Vec::new(),
    );
    assert!(write.env.contains(&unset));
}

#[test]
fn each_allowed_command_is_one_allowed_tools_flag() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    options.commands = vec!["cargo".into(), "git status".into()];
    let args = arguments(&options);
    assert!(contains(&args, &["--allowedTools", "Bash(cargo:*)"]));
    assert!(contains(&args, &["--allowedTools", "Bash(git status:*)"]));
    assert_eq!(args.iter().filter(|a| *a == "--allowedTools").count(), 2);
    options.commands.clear();
    assert!(!arguments(&options).iter().any(|a| a == "--allowedTools"));
}

#[test]
fn a_job_with_commands_is_denied_arguments_that_leave_the_folder() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    options.commands = vec!["git diff".into()];
    let args = arguments(&options);
    for pattern in super::super::command_scope::CLAUDE_DENIED {
        assert!(
            contains(&args, &["--disallowedTools", pattern]),
            "{pattern}"
        );
    }
    options.commands.clear();
    assert!(!arguments(&options).iter().any(|a| a == "--disallowedTools"));
    options.write = false;
    options.commands = vec!["git diff".into()];
    assert!(!arguments(&options).iter().any(|a| a == "--disallowedTools"));
}

#[test]
fn the_footer_says_when_the_commands_came_from_the_checks_file() {
    let text = note_with_commands(
        &["cargo fmt".to_string()],
        &[],
        Some(".notchling/checks.json"),
    );
    assert!(text.contains(
        "run only these commands: cargo fmt. These commands come from .notchling/checks.json in this folder."
    ));
    assert!(!note_with_commands(&["cargo fmt".to_string()], &[], None).contains("come from"));
}

#[test]
fn a_refused_command_stops_the_job_early_and_names_the_command() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    let ask = asks("t1", "Bash", r#"{"command":"cargo test"}"#);
    let refused = answers_refused("t1");
    rig.claude
        .push(FakeRun::held(&[INIT, ask.as_str(), refused.as_str(), SAID]));
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    let outcome = run(&options, &rig.deps);
    assert_eq!(
        outcome.error.as_deref(),
        Some("Needs a command it may not run: cargo test")
    );
    assert!(rig.claude.processes()[0].kills() >= 1);
}

#[test]
fn a_refused_tool_that_is_not_bash_is_named_by_its_tool() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    let ask = asks("t2", "WebFetch", r#"{"url":"https://example.com"}"#);
    let refused = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t2","is_error":true,"content":[{"type":"text","text":"Claude requested permissions to use WebFetch, but you haven't granted it yet."}]}]}}"#;
    rig.claude
        .push(FakeRun::held(&[INIT, ask.as_str(), refused]));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(
        outcome.error.as_deref(),
        Some("Needs a command it may not run: WebFetch")
    );
}

#[test]
fn an_ordinary_tool_error_does_not_stop_the_job() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    let ask = asks("t3", "Read", r#"{"file_path":"/nope"}"#);
    let failed = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t3","is_error":true,"content":"File does not exist."}]}}"#;
    rig.claude
        .push(FakeRun::ok(&[INIT, ask.as_str(), failed, RESULT]));
    let outcome = run(&rig.options(Tool::Claude, "x"), &rig.deps);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.reply, "Line 3 looks off.");
    assert_eq!(rig.claude.processes()[0].kills(), 0);
}

#[test]
fn the_first_refusal_is_kept_and_the_asked_map_stays_bounded() {
    let mut seen = Seen::default();
    read_event(&asks("t1", "Bash", r#"{"command":"ls"}"#), &mut seen);
    read_event(&asks("t2", "Bash", r#"{"command":"rm x"}"#), &mut seen);
    read_event(&answers_refused("t1"), &mut seen);
    read_event(&answers_refused("t2"), &mut seen);
    assert_eq!(seen.refused.as_deref(), Some("ls"));
    for n in 0..300 {
        read_event(&asks(&format!("n{n}"), "Read", "{}"), &mut seen);
    }
    assert!(seen.asked.len() <= MAX_ASKED);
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

struct RefusesThenHangs {
    lines: std::sync::Mutex<std::collections::VecDeque<String>>,
}

impl ToolProcess for RefusesThenHangs {
    fn next(&self) -> Next {
        let line = self
            .lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        match line {
            Some(text) => Next::Line(crate::tools::codex::process::ToolLine {
                stream: Stream::Out,
                text,
            }),
            None => {
                std::thread::sleep(Duration::from_secs(3600));
                Next::Exited(ExitInfo {
                    code: None,
                    signaled: true,
                })
            }
        }
    }
    fn interrupt(&self) {}
    fn pid(&self) -> Option<u32> {
        Some(4343)
    }
}

struct SpawnsRefusal;

impl crate::tools::codex::process::ToolSpawner for SpawnsRefusal {
    fn spawn(
        &self,
        _spec: &TurnSpec,
    ) -> Result<Arc<dyn ToolProcess>, crate::tools::codex::process::SpawnError> {
        let lines = [
            INIT.to_string(),
            asks("t9", "Bash", r#"{"command":"cargo build"}"#),
            answers_refused("t9"),
        ];
        Ok(Arc::new(RefusesThenHangs {
            lines: std::sync::Mutex::new(lines.into_iter().collect()),
        }))
    }
}

#[test]
fn a_refused_job_whose_child_will_not_exit_still_returns_with_the_refusal() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.deps.claude = Arc::new(SpawnsRefusal);
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    options.timeout = Duration::from_secs(600);
    let (tx, rx) = std::sync::mpsc::channel();
    let deps = rig.deps.clone();
    std::thread::spawn(move || {
        let _ = tx.send(run(&options, &deps));
    });
    let outcome = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the job returned");
    assert!(!outcome.timed_out);
    assert_eq!(
        outcome.error.as_deref(),
        Some("Needs a command it may not run: cargo build")
    );
}

#[test]
fn an_allowed_command_whose_output_mentions_permissions_does_not_stop_the_job() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    let ask = asks("t4", "Bash", r#"{"command":"rg granted"}"#);
    let failed = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t4","is_error":true,"content":"src/a.rs: Claude requested permissions to use Bash, but you haven't granted it yet."}]}}"#;
    rig.claude
        .push(FakeRun::ok(&[INIT, ask.as_str(), failed, RESULT]));
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    options.commands = vec!["rg".into()];
    let outcome = run(&options, &rig.deps);
    assert_eq!(outcome.error, None);
    assert_eq!(rig.claude.processes()[0].kills(), 0);
}

#[test]
fn a_refusal_given_as_a_list_of_strings_is_read() {
    let mut seen = Seen::default();
    read_event(&asks("s1", "Bash", r#"{"command":"make"}"#), &mut seen);
    read_event(
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s1","is_error":true,"content":["Claude requested permissions to use Bash, but you haven't granted it yet."]}]}}"#,
        &mut seen,
    );
    assert_eq!(seen.refused.as_deref(), Some("make"));
}

#[test]
fn a_full_asked_map_forgets_only_its_oldest_call() {
    let mut seen = Seen::default();
    for n in 0..MAX_ASKED {
        read_event(&asks(&format!("n{n}"), "Read", "{}"), &mut seen);
    }
    read_event(&asks("last", "Bash", r#"{"command":"ls"}"#), &mut seen);
    assert_eq!(seen.asked.len(), MAX_ASKED);
    assert!(!seen.asked.contains_key("n0"));
    assert!(seen.asked.contains_key("n1"));
    read_event(&answers_refused("n1"), &mut seen);
    assert_eq!(seen.refused.as_deref(), Some("Read"));
}

const REVIEW: &str = r#"{"type":"assistant","session_id":"5f1c-session","message":{"content":[{"type":"text","text":"Findings: line 3 drops the error."}]}}"#;
const HOOK_FEEDBACK: &str = r#"{"type":"user","session_id":"5f1c-session","message":{"role":"user","content":"Stop hook feedback:\n- [notchling hook --gate]: Checks failed: guard-lint timed out"}}"#;
const ANSWERS_HOOK: &str = r#"{"type":"assistant","session_id":"5f1c-session","message":{"content":[{"type":"text","text":"Nothing changed; my review stands as given."}]}}"#;
const HOOK_RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"5f1c-session","result":"Nothing changed; my review stands as given."}"#;

#[test]
fn the_answer_before_a_stop_hook_continuation_is_kept() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.claude.push(FakeRun::ok(&[
        INIT,
        REVIEW,
        HOOK_FEEDBACK,
        ANSWERS_HOOK,
        HOOK_RESULT,
    ]));
    let outcome = run(&rig.options(Tool::Claude, "review this"), &rig.deps);
    assert_eq!(outcome.error, None);
    assert!(outcome
        .reply
        .starts_with("Findings: line 3 drops the error."));
    assert!(outcome.reply.ends_with("my review stands as given."));
}

const STOP_SUMMARY: &str =
    r#"{"type":"system","subtype":"stop_hook_summary","session_id":"5f1c-session"}"#;

#[test]
fn a_stop_hook_marked_by_a_system_line_keeps_the_answer_too() {
    let mut seen = Seen::default();
    for line in [REVIEW, STOP_SUMMARY, ANSWERS_HOOK, HOOK_RESULT] {
        read_event(line, &mut seen);
    }
    assert_eq!(
        seen.kept_reply(),
        "Findings: line 3 drops the error.\n\nNothing changed; my review stands as given."
    );
}

#[test]
fn a_second_stop_hook_marker_after_the_continuation_keeps_the_answer() {
    let mut seen = Seen::default();
    for line in [
        REVIEW,
        HOOK_FEEDBACK,
        ANSWERS_HOOK,
        STOP_SUMMARY,
        HOOK_RESULT,
    ] {
        read_event(line, &mut seen);
    }
    assert_eq!(
        seen.kept_reply(),
        "Findings: line 3 drops the error.\n\nNothing changed; my review stands as given."
    );
}

#[test]
fn a_stop_hook_that_lets_the_turn_end_leaves_the_reply_alone() {
    let mut seen = Seen::default();
    for line in [SAID, STOP_SUMMARY, RESULT] {
        read_event(line, &mut seen);
    }
    assert_eq!(seen.kept_reply(), "Line 3 looks off.");
}

#[test]
fn a_read_only_job_tells_the_stop_hook_to_skip_the_gate() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(target(None));
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    run(&rig.options(Tool::Claude, "review this"), &rig.deps);
    let mut options = rig.options(Tool::Claude, "change it");
    options.write = true;
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    run(&options, &rig.deps);
    let specs = rig.claude.specs();
    let flag = |i: usize| {
        specs[i]
            .env
            .iter()
            .find(|(k, _)| k == "NOTCHLING_DELEGATE_READ_ONLY")
            .map(|(_, v)| v.clone())
    };
    assert_eq!(flag(0), Some(Some("1".to_string())));
    assert_eq!(flag(1), Some(None));
}
