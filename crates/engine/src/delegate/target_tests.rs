use super::*;
use crate::delegate::test_support::rig;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const DEADLINE: &str = "<deadline>";
const SLACK_MS: u128 = 60_000;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn env(key: &str, value: Option<&str>) -> (String, Option<String>) {
    (key.to_string(), value.map(str::to_string))
}

fn pinned(list: &[(String, Option<String>)], timeout: Duration) -> Vec<(String, Option<String>)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    list.iter()
        .map(|(key, value)| {
            if key != "NOTCHLING_DELEGATE_DEADLINE_MS" {
                return (key.clone(), value.clone());
            }
            let at: u128 = value
                .as_deref()
                .and_then(|v| v.parse().ok())
                .expect("a deadline in milliseconds");
            let latest = now + timeout.as_millis();
            assert!(
                at + SLACK_MS >= latest && at <= latest + SLACK_MS,
                "{at} vs {latest}"
            );
            (key.clone(), Some(DEADLINE.to_string()))
        })
        .collect()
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
fn each_tool_answers_for_itself_whether_it_keeps_its_tools_off() {
    for tool in ["claude", "Claude", "agent"] {
        assert!(keeps_tools_off(tool), "{tool}");
    }
    for tool in ["agy", "antigravity", "codex", "gemini", "none", ""] {
        assert!(!keeps_tools_off(tool), "{tool}");
    }
    for tool in ["claude", "agent", "agy", "antigravity"] {
        assert!(may_answer_outside_text(tool), "{tool}");
    }
    for tool in ["codex", "gemini", "none", ""] {
        assert!(!may_answer_outside_text(tool), "{tool}");
    }
    assert!(claims_account("claude"));
    for tool in ["codex", "agy", "agent", "gemini"] {
        assert!(!claims_account(tool), "{tool}");
    }
}

#[test]
fn a_model_id_loses_only_the_prefix_its_tool_names() {
    assert_eq!(bare_model("claude-opus-5-6"), "opus-5-6");
    assert_eq!(bare_model("claude-claude-opus"), "claude-opus");
    for model in ["opus", "gpt-6.3-astra", "gemini-4-carbon", "claude", ""] {
        assert_eq!(bare_model(model), model);
    }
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
    let home = rig.root.join("codex-home").to_string_lossy().into_owned();
    assert_eq!(
        pinned(&spec.env, options.timeout),
        vec![
            env("NO_COLOR", None),
            env("PATH", Some("/fake/bin")),
            env("NOTCHLING_DELEGATE_DEPTH", Some("1")),
            env("NOTCHLING_DELEGATE_DEADLINE_MS", Some(DEADLINE)),
            env("CODEX_HOME", Some(&home)),
        ]
    );
    assert!(!spec.own_group);
    assert_eq!(spec.stdin, None);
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
    let mut args = strings(&[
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
    ]);
    for pattern in super::super::command_scope::CLAUDE_DENIED {
        args.extend(strings(&["--disallowedTools", pattern]));
    }
    assert_eq!(spec.args, args);
    let mut expected = vec![
        env("NO_COLOR", None),
        env("PATH", Some("/fake/bin")),
        env("NOTCHLING_DELEGATE_DEPTH", Some("1")),
        env("NOTCHLING_DELEGATE_DEADLINE_MS", Some(DEADLINE)),
        env("CLAUDE_CONFIG_DIR", None),
        env("NOTCHLING_DELEGATE_JOB", None),
        env("NOTCHLING_DELEGATE_READ_ONLY", None),
    ];
    for scrubbed in [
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
        expected.push(env(scrubbed, None));
    }
    if options.write {
        expected.push(env("CARGO_TARGET_DIR", None));
        expected.push(env("CARGO_INCREMENTAL", Some("0")));
    }
    assert_eq!(pinned(&spec.env, options.timeout), expected);
    assert!(spec.own_group);
    assert!(spec.stdin.as_deref().is_some_and(|p| p.contains("fix it")));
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
    assert_eq!(
        pinned(&spec.env, options.timeout),
        vec![env("NOTCHLING_DELEGATE_DEADLINE_MS", Some(DEADLINE))]
    );
}

#[test]
fn antigravity_with_its_own_home_gets_that_home_and_its_tools() {
    let mut rig = rig(AcpFake::new());
    let root = rig.root.join("agy");
    let home = root.join("home");
    rig.deps.agy_home = Some(home.clone());
    let options = rig.options(Tool::Agy, "look");
    let spec = of(Tool::Agy)
        .launch(&Job::of(&options), &rig.deps)
        .expect("agy is installed");
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    let without_rustup: Vec<(String, Option<String>)> = pinned(&spec.env, options.timeout)
        .into_iter()
        .filter(|(k, _)| k != "RUSTUP_HOME")
        .collect();
    assert_eq!(
        without_rustup,
        vec![
            env("NOTCHLING_DELEGATE_DEADLINE_MS", Some(DEADLINE)),
            env("CARGO_HOME", Some(&text(home.join(".cargo")))),
            env("GIT_CONFIG_GLOBAL", Some(&text(home.join(".gitconfig")))),
            env("GH_CONFIG_DIR", Some(&text(home.join(".config/gh")))),
            env("SSH_TTY", Some("notchling-refresh")),
            env("BROWSER", Some(&text(root.join("bin/open")))),
            env("AGY_CLI_DISABLE_AUTO_UPDATE", Some("true")),
            env("ANTIGRAVITY_DISABLE_EMBEDDED_RIPGREP", Some("true")),
            env("TMPDIR", Some(&text(root.join("tmp")))),
            env("HOME", Some(&text(home.clone()))),
        ]
    );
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
