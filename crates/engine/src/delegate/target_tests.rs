use super::*;
use crate::delegate::claude_run;
use crate::delegate::codex_run;
use crate::delegate::test_support::rig;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use std::path::{Path, PathBuf};

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn each_tool_has_one_target_named_after_it() {
    for tool in [Tool::Codex, Tool::Agy, Tool::Claude] {
        let target = of(tool);
        assert_eq!(target.tool(), tool);
        assert_eq!(target.name(), tool.raw());
        assert_eq!(target.title(), tool.title());
    }
    assert!(!of(Tool::Claude).uses_seats());
    assert!(of(Tool::Codex).uses_seats());
    assert!(of(Tool::Agy).uses_seats());
    assert!(is_agent("agent"));
    assert!(is_agent("Agent"));
    assert!(!is_agent("codex"));
}

#[test]
fn codex_builds_the_same_argv_as_today() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Codex, "review this");
    options.model = Some("gpt-x".into());
    options.effort = Some("high".into());
    let spec = of(Tool::Codex)
        .launch(&Job::of(&options), &rig.deps)
        .expect("codex is installed");
    assert_eq!(spec.program, PathBuf::from("/fake/codex"));
    assert_eq!(
        spec.args,
        strings(&[
            "exec",
            "--json",
            "--skip-git-repo-check",
            "-c",
            "sandbox_mode=\"read-only\"",
            "-m",
            "gpt-x",
            "-c",
            "model_reasoning_effort=\"high\"",
            "-C",
            &options.folder,
            "review this",
        ])
    );
    let today = codex_run::spec(
        &options,
        &rig.deps,
        Path::new("/fake/codex"),
        &rig.deps.codex_home,
    );
    assert_eq!(spec, today);
}

#[test]
fn codex_write_opens_the_workspace_sandbox_and_its_network() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Codex, "fix it");
    options.write = true;
    let spec = of(Tool::Codex)
        .launch(&Job::of(&options), &rig.deps)
        .expect("codex is installed");
    assert_eq!(
        spec.args,
        strings(&[
            "exec",
            "--json",
            "--skip-git-repo-check",
            "-c",
            "sandbox_mode=\"workspace-write\"",
            "-c",
            "sandbox_workspace_write.network_access=true",
            "-C",
            &options.folder,
            "fix it",
        ])
    );
}

#[test]
fn claude_builds_the_same_argv_as_today() {
    let rig = rig(AcpFake::new());
    let mut options = rig.options(Tool::Claude, "fix it");
    options.model = Some("opus".into());
    options.effort = Some("high".into());
    options.write = true;
    options.commands = vec!["cargo test".into()];
    let spec = of(Tool::Claude)
        .launch(&Job::of(&options), &rig.deps)
        .expect("claude is installed");
    assert_eq!(
        spec.args,
        strings(&[
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--model",
            "opus",
            "--effort",
            "high",
            "--permission-mode",
            "acceptEdits",
            "--allowedTools",
            "Bash(cargo test:*)",
        ])
    );
    assert_eq!(spec.args, claude_run::arguments(&options));
    assert_eq!(spec.stdin, Some(claude_run::prompt_of(&options)));
}

#[test]
fn claude_read_only_runs_in_plan_mode() {
    let rig = rig(AcpFake::new());
    let options = rig.options(Tool::Claude, "look");
    let spec = of(Tool::Claude)
        .launch(&Job::of(&options), &rig.deps)
        .expect("claude is installed");
    assert_eq!(
        spec.args,
        strings(&[
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-mode",
            "plan",
        ])
    );
}

#[test]
fn antigravity_starts_agy_acp_in_the_folder() {
    let rig = rig(AcpFake::new());
    let options = rig.options(Tool::Agy, "look");
    let spec = of(Tool::Agy)
        .launch(&Job::of(&options), &rig.deps)
        .expect("agy is installed");
    assert_eq!(spec.program, PathBuf::from("/fake/agy"));
    assert_eq!(spec.args, strings(&["acp"]));
    assert_eq!(spec.cwd, options.folder);
    assert!(spec
        .env
        .iter()
        .any(|(k, _)| k == crate::ask::DEADLINE_VARIABLE));
}

#[test]
fn a_missing_binary_makes_a_target_unavailable() {
    let mut rig = rig(AcpFake::new());
    assert_eq!(of(Tool::Codex).availability(&rig.deps), Availability::Ready);
    rig.deps.codex_binary = None;
    rig.deps.agy_binary = None;
    rig.deps.claude_binary = None;
    for tool in [Tool::Codex, Tool::Agy, Tool::Claude] {
        let available = of(tool).availability(&rig.deps);
        assert!(
            matches!(available, Availability::NotInstalled(_)),
            "{tool:?}"
        );
        assert!(available.why().is_some());
        let options = rig.options(tool, "x");
        assert_eq!(of(tool).launch(&Job::of(&options), &rig.deps), None);
    }
}

#[test]
fn each_target_reads_its_own_reply() {
    let rig = rig(AcpFake::new());
    let job = Job::of(&rig.options(Tool::Codex, "x"));
    let codex = of(Tool::Codex).parse(
        concat!(
            r#"{"type":"thread.started","thread_id":"t1"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"type":"agent_message","text":"ok"}}"#,
            "\n",
            r#"{"type":"turn.completed","usage":{"input_tokens":3,"output_tokens":4}}"#,
        ),
        &job,
        &rig.deps,
    );
    assert_eq!(codex.session.as_deref(), Some("t1"));
    assert_eq!(codex.text, "ok");
    assert_eq!(codex.tokens, Some(7));

    let claude = of(Tool::Claude).parse(
        r#"{"type":"result","session_id":"s1","result":"done","usage":{"input_tokens":1,"output_tokens":2},"total_cost_usd":0.5}"#,
        &job,
        &rig.deps,
    );
    assert_eq!(claude.session.as_deref(), Some("s1"));
    assert_eq!(claude.text, "done");
    assert_eq!(claude.tokens, Some(3));
    assert_eq!(claude.cost_usd, Some(0.5));

    let agy = of(Tool::Agy).parse(
        concat!(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"a1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"he"}}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"a1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"llo"}}}}"#,
        ),
        &job,
        &rig.deps,
    );
    assert_eq!(agy.session.as_deref(), Some("a1"));
    assert_eq!(agy.text, "hello");
}
