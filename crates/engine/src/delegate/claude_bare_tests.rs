use super::*;
use crate::delegate::claude_network;
use crate::delegate::claude_run::{run, spec_with};
use crate::delegate::deps::ClaudeTarget;
use crate::delegate::options::{Options, Tool};
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::FakeRun;
use crate::tools::codex::plan::TurnSpec;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s-1","model":"claude-opus-9","tools":[],"mcp_servers":[],"skills":[]}"#;
const SAID: &str = r#"{"type":"assistant","session_id":"s-1","message":{"content":[{"type":"text","text":"Looking."}]}}"#;
const ECHO: &str = r#"{"type":"user","session_id":"s-1","message":{"content":"review this"}}"#;
const RESULT: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"s-1","result":"Fine.","usage":{"input_tokens":8,"output_tokens":2}}"#;

type Reports = Arc<Mutex<Vec<Option<String>>>>;

fn bare_rig() -> (Rig, Reports) {
    let mut rig = rig(AcpFake::new());
    rig.deps.tools_off = true;
    rig.deps.claude_target = Some(ClaudeTarget {
        account: "acct-1".into(),
        email: "b@example.com".into(),
        config_dir: None,
        job: "job-1".into(),
        reason: None,
    });
    let reports = Reports::default();
    let seen = reports.clone();
    rig.deps.claude_done = Some(Arc::new(move |_, outcome| {
        seen.lock().unwrap().push(outcome.error.clone());
    }));
    (rig, reports)
}

fn asked(rig: &Rig) -> Options {
    let mut options = rig.options(Tool::Claude, "review this");
    options.timeout = Duration::from_secs(60);
    options
}

#[test]
fn a_run_without_tools_gets_exactly_these_arguments() {
    let (mut rig, _) = bare_rig();
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    rig.deps.clean = true;
    let mut options = asked(&rig);
    options.model = Some("opus".into());
    options.effort = Some("high".into());
    run(&options, &rig.deps);
    let spec = rig.claude.specs().remove(0);
    let wanted = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--model",
        "opus",
        "--effort",
        "high",
        "--permission-mode",
        "plan",
        "--tools",
        "",
        "--strict-mcp-config",
        "--safe-mode",
        "--disable-slash-commands",
        "--no-session-persistence",
    ];
    assert_eq!(spec.args, wanted);
    let prompt = spec.stdin.expect("a prompt");
    assert!(prompt.starts_with("review this\n\n"));
    assert!(prompt.ends_with(NOTE_NO_TOOLS));
}

#[test]
fn a_run_without_tools_never_attaches_a_file_the_prompt_names() {
    let name = "CLAUDE_CODE_DISABLE_ATTACHMENTS";
    let off = (name.to_string(), Some("1".to_string()));
    let set = |spec: &TurnSpec| -> Vec<(String, Option<String>)> {
        spec.env
            .iter()
            .filter(|(key, _)| key == name)
            .cloned()
            .collect()
    };
    let (mut rig, _) = bare_rig();
    rig.claude.push(FakeRun::ok(&[INIT, RESULT]));
    let mut options = asked(&rig);
    options.prompt = "see @note.txt and @/made/up/path".into();
    run(&options, &rig.deps);
    assert_eq!(
        set(&rig.claude.specs().remove(0)),
        std::slice::from_ref(&off)
    );
    let program = PathBuf::from("/fake/claude");
    let present = [name.to_string()];
    let spec = spec_with(&options, &rig.deps, program.clone(), present.clone());
    assert_eq!(set(&spec), [off]);
    rig.deps.tools_off = false;
    let spec = spec_with(&options, &rig.deps, program, present);
    assert!(set(&spec).is_empty());
}

#[test]
fn an_empty_init_runs_to_the_end() {
    let (rig, reports) = bare_rig();
    rig.claude.push(FakeRun::ok(&[INIT, SAID, RESULT]));
    let outcome = run(&asked(&rig), &rig.deps);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.reply, "Fine.");
    assert_eq!(outcome.tokens, Some(10));
    assert_eq!(*reports.lock().unwrap(), [None]);
}

#[test]
fn a_tool_a_server_a_missing_list_or_an_early_answer_stops_the_run() {
    let init = |rest: &str| format!(r#"{{"type":"system","subtype":"init"{rest}}}"#);
    let first = [
        init(r#","tools":["Bash"],"mcp_servers":[]"#),
        init(r#","tools":[],"mcp_servers":[{"name":"x","status":"connected"}]"#),
        init(r#","mcp_servers":[]"#),
        init(r#","tools":[]"#),
        init(r#","tools":null,"mcp_servers":[]"#),
        SAID.to_string(),
        ECHO.to_string(),
        RESULT.to_string(),
    ];
    for line in &first {
        let (rig, reports) = bare_rig();
        rig.claude.push(FakeRun::held(&[line, SAID, RESULT]));
        let outcome = run(&asked(&rig), &rig.deps);
        assert_eq!(outcome.error.as_deref(), Some(KEPT_TOOLS), "{line}");
        assert!(!outcome.timed_out, "{line}");
        assert_eq!(outcome.reply, "", "{line}");
        assert_eq!(outcome.tokens, None, "{line}");
        assert_eq!(
            *reports.lock().unwrap(),
            [Some(KEPT_TOOLS.to_string())],
            "{line}"
        );
    }
}

#[test]
fn a_later_init_that_names_a_tool_stops_the_run_too() {
    let (rig, _) = bare_rig();
    let second = r#"{"type":"system","subtype":"init","tools":["Read"],"mcp_servers":[]}"#;
    rig.claude
        .push(FakeRun::held(&[INIT, SAID, second, RESULT]));
    let outcome = run(&asked(&rig), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(KEPT_TOOLS));
    assert_eq!(outcome.reply, "");
}

#[test]
fn a_run_that_ends_without_an_init_fails() {
    let (rig, _) = bare_rig();
    rig.claude.push(FakeRun::ok(&[]));
    let outcome = run(&asked(&rig), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(KEPT_TOOLS));
}

#[test]
fn a_clearer_error_is_kept_when_no_init_came() {
    let old = "error: unknown option '--safe-mode'";
    let (rig, _) = bare_rig();
    rig.claude.push(FakeRun::ok(&[]).stderr(old).exiting(1));
    let outcome = run(&asked(&rig), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some(old));
    let failed =
        r#"{"type":"result","subtype":"success","is_error":true,"result":"Credit is too low"}"#;
    let (rig, _) = bare_rig();
    rig.claude.push(FakeRun::ok(&[failed]).exiting(1));
    let outcome = run(&asked(&rig), &rig.deps);
    assert_eq!(outcome.error.as_deref(), Some("Credit is too low"));
    assert_eq!(outcome.reply, "");
}

#[test]
fn write_commands_and_a_session_are_refused_before_anything_starts() {
    let changes: [fn(&mut Options); 3] = [
        |o| o.write = true,
        |o| o.commands = vec!["cargo".into()],
        |o| o.session = Some("old".into()),
    ];
    for change in changes {
        let (rig, _) = bare_rig();
        let mut options = asked(&rig);
        change(&mut options);
        let outcome = run(&options, &rig.deps);
        assert_eq!(outcome.error.as_deref(), Some(NEEDS_NOTHING));
        assert!(rig.claude.specs().is_empty());
    }
}

#[test]
fn a_lost_network_is_not_resumed_without_tools() {
    let (rig, reports) = bare_rig();
    let dropped = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","api_error":"connection_failed","result":"API Error: Connection dropped (ECONNRESET)."}"#;
    rig.claude.push(FakeRun::ok(&[INIT, dropped]).exiting(1));
    let outcome = claude_network::run(&asked(&rig), &rig.deps, &mut Vec::new());
    assert_eq!(
        outcome.error.as_deref(),
        Some("API Error: Connection dropped (ECONNRESET).")
    );
    assert_eq!(rig.claude.specs().len(), 1);
    assert_eq!(reports.lock().unwrap().len(), 1);
}
