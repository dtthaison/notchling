use super::adapters::{
    adapter, login_lines, of_row, parse, row_tool, sends_login, Fence, LoginHandOff, ADAPTERS,
    AGENT_RUN, ENDPOINT_ON_WORKER, LOGIN_ON_WORKER,
};
use super::agent_job::{agent_argv, agent_command, endpoint_missing, quote, AgentJob};
use super::core::{start_wait, CALL_MS, START_CALL_MS};
use super::id::{tool_of, Tool};
use crate::versions;
use serde_json::json;

#[test]
fn every_tool_has_its_own_adapter() {
    assert_eq!(ADAPTERS.len(), Tool::ALL.len());
    for (i, tool) in Tool::ALL.into_iter().enumerate() {
        assert_eq!(ADAPTERS[i].tool, tool);
        assert_eq!(adapter(tool).tool, tool);
    }
}

#[test]
fn names_parse_to_their_tool_and_nothing_else_does() {
    for (name, tool) in [
        ("claude", Tool::Claude),
        ("codex", Tool::Codex),
        ("agy", Tool::Agy),
        ("antigravity", Tool::Agy),
        ("agent", Tool::Agent),
        ("notchling", Tool::Agent),
        ("shell", Tool::Shell),
        (" Agent ", Tool::Agent),
    ] {
        assert_eq!(parse(name), Some(tool), "{name}");
        assert_eq!(Tool::parse(name), Some(tool), "{name}");
    }
    for name in ["gemini", "", "claude-desktop", "notchling-agentx"] {
        assert_eq!(parse(name), None, "{name}");
    }
}

#[test]
fn a_row_id_names_its_tool_and_an_unknown_one_names_none() {
    for (id, tool) in [
        ("0b5c1d2e-1111-4222-8333-944455556666", Some(Tool::Claude)),
        ("1234abcd", Some(Tool::Claude)),
        ("s1", Some(Tool::Claude)),
        ("codex:t1", Some(Tool::Codex)),
        ("codex-new:t1", Some(Tool::Codex)),
        ("agy:a1", Some(Tool::Agy)),
        ("antigravity-new:a1", Some(Tool::Agy)),
        ("notchling:n1", Some(Tool::Agent)),
        ("shell:j1", Some(Tool::Shell)),
        ("gemini:g1", None),
        ("node/s1", None),
        ("", None),
    ] {
        assert_eq!(of_row(id), tool, "{id}");
    }
}

#[test]
fn a_named_tool_wins_over_the_id_and_an_unknown_name_is_none() {
    assert_eq!(row_tool(Some("antigravity"), "s1"), Some(Tool::Agy));
    assert_eq!(row_tool(Some("gemini"), "s1"), None);
    assert_eq!(row_tool(None, "notchling:n1"), Some(Tool::Agent));
}

#[test]
fn row_names_follow_the_contract() {
    let names: Vec<&str> = Tool::ALL.iter().map(|t| adapter(*t).row_name()).collect();
    assert_eq!(
        names,
        ["claude", "codex", "antigravity", "shell", "notchling"]
    );
}

#[test]
fn each_tool_starts_through_its_own_op_and_folder_key() {
    let got: Vec<(&str, &str)> = Tool::ALL
        .iter()
        .map(|t| (adapter(*t).op, adapter(*t).folder))
        .collect();
    assert_eq!(
        got,
        [
            ("session.new", "folder"),
            ("codex.send", "draft_folder"),
            ("agy.send", "draft_folder"),
            ("shell.run", "cwd"),
            (AGENT_RUN, "folder"),
        ]
    );
    assert_eq!(start_wait(Tool::Claude), START_CALL_MS);
    for tool in [Tool::Codex, Tool::Agy, Tool::Shell, Tool::Agent] {
        assert_eq!(start_wait(tool), CALL_MS);
    }
}

#[test]
fn notchling_agent_needs_no_installed_tool_check() {
    assert_eq!(tool_of(Tool::Agent), None);
    assert_eq!(tool_of(Tool::Agy), Some(versions::Tool::Agy));
    assert_eq!(Tool::Agent.title(), "Notchling Agent");
}

#[test]
fn only_claude_sends_a_login_and_the_others_say_so() {
    assert!(sends_login(Tool::Claude));
    for tool in [Tool::Codex, Tool::Agy, Tool::Agent, Tool::Shell] {
        assert!(!sends_login(tool), "{tool:?}");
    }
    let lines = login_lines();
    let got: Vec<(&str, LoginHandOff, &str)> =
        lines.iter().map(|l| (l.tool, l.hand_off, l.note)).collect();
    assert_eq!(got.len(), 4, "a shell job has no login");
    assert_eq!(got[0].1, LoginHandOff::Sent);
    assert_eq!(got[1], ("codex", LoginHandOff::NotSent, LOGIN_ON_WORKER));
    assert_eq!(got[2], ("agy", LoginHandOff::NotSent, LOGIN_ON_WORKER));
    assert_eq!(got[3], ("agent", LoginHandOff::NotSent, ENDPOINT_ON_WORKER));
    assert_eq!(
        serde_json::to_value(&lines[1]).unwrap()["hand_off"],
        json!("not_sent")
    );
}

#[test]
fn the_fence_is_per_tool() {
    assert_eq!(adapter(Tool::Claude).fence, Fence::Hook);
    assert_eq!(adapter(Tool::Codex).fence, Fence::Interrupt);
    for tool in [Tool::Agy, Tool::Agent, Tool::Shell] {
        assert_eq!(adapter(tool).fence, Fence::NotMain, "{tool:?}");
        assert!(!adapter(tool).may_be_main());
    }
}

#[test]
fn an_agent_job_runs_notchling_agent_print_with_its_endpoint() {
    let args = json!({"folder": "/w/app", "text": "fix it", "endpoint": "local", "model": "m1"});
    let job = AgentJob::of(&args).unwrap();
    assert_eq!(
        agent_argv("/opt/notchling", &job),
        [
            "/opt/notchling",
            "agent",
            "/w/app",
            "-p",
            "fix it",
            "--endpoint",
            "local",
            "--model",
            "m1"
        ]
    );
    let no_model = json!({"folder": "/w", "text": "it's", "endpoint": "e"});
    let job = AgentJob::of(&no_model).unwrap();
    assert_eq!(
        agent_command("/x", &job),
        "'/x' 'agent' '/w' '-p' 'it'\\''s' '--endpoint' 'e'"
    );
}

#[test]
fn an_agent_job_without_an_endpoint_is_refused() {
    let args = json!({"folder": "/w", "text": "hi"});
    assert_eq!(AgentJob::of(&args).unwrap_err(), "endpoint is needed");
    let blank = json!({"folder": "/w", "text": "hi", "endpoint": "  "});
    assert!(AgentJob::of(&blank).is_err());
    let relative = json!({"folder": "w", "text": "hi", "endpoint": "e"});
    assert!(AgentJob::of(&relative).is_err());
    assert!(endpoint_missing("local").contains("no endpoint named local"));
}

#[test]
fn quoting_keeps_every_byte_inside_one_word() {
    assert_eq!(quote("a b"), "'a b'");
    assert_eq!(quote("$(x)"), "'$(x)'");
    assert_eq!(quote("'"), "''\\'''");
}
