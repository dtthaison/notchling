use super::adapters::{adapter, of_row, parse, row_tool, Fence, ADAPTERS, AGENT_RUN};
use super::agent_job::{agent_argv, agent_command, endpoint_missing, quote, AgentJob};
use super::core::{start_wait, CALL_MS, START_CALL_MS};
use super::id::{tool_of, Tool};
use notchling_engine::versions;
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
fn a_row_id_names_its_tool_and_any_other_id_is_claude_code() {
    for (id, tool) in [
        ("codex:t1", Tool::Codex),
        ("codex-new:t1", Tool::Codex),
        ("agy:a1", Tool::Agy),
        ("agy-new:a1", Tool::Agy),
        ("antigravity:a1", Tool::Agy),
        ("antigravity-new:a1", Tool::Agy),
        ("notchling:n1", Tool::Agent),
        ("notchling-new:n1", Tool::Agent),
        ("shell:j1", Tool::Shell),
    ] {
        assert_eq!(of_row(id), Some(tool), "{id}");
    }
    for id in [
        "0b5c1d2e-1111-4222-8333-944455556666",
        "1234abcd",
        "s1",
        "0123456789abcdef/0b5c1d2e-1111-4222-8333-944455556666",
        "m1/1234abcd",
        "node/s1",
    ] {
        assert_eq!(of_row(id), Some(Tool::Claude), "{id}");
        assert_eq!(row_tool(None, id), Some(Tool::Claude), "{id}");
    }
    assert_eq!(of_row("0123456789abcdef/codex:t1"), Some(Tool::Codex));
    for id in [
        "gemini:abc",
        "0123456789abcdef/gemini:abc",
        "job:abcd1234",
        "",
    ] {
        assert_eq!(of_row(id), None, "{id}");
        assert_eq!(row_tool(None, id), None, "{id}");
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
fn the_fence_is_per_tool() {
    assert_eq!(adapter(Tool::Claude).fence, Fence::Hook);
    assert_eq!(adapter(Tool::Codex).fence, Fence::Interrupt);
    for tool in [Tool::Agy, Tool::Agent, Tool::Shell] {
        assert_eq!(adapter(tool).fence, Fence::NotMain, "{tool:?}");
        assert!(!adapter(tool).may_be_main());
    }
}

#[cfg(unix)]
const W: &str = "/w";
#[cfg(not(unix))]
const W: &str = r"C:\w";

#[test]
fn an_agent_job_runs_notchling_agent_print_with_its_endpoint() {
    let app = format!("{W}/app");
    let args = json!({"folder": app, "text": "fix it", "endpoint": "local", "model": "m1"});
    let job = AgentJob::of(&args).unwrap();
    assert_eq!(
        agent_argv("/opt/notchling", &job),
        [
            "/opt/notchling",
            "agent",
            app.as_str(),
            "-p",
            "fix it",
            "--endpoint",
            "local",
            "--model",
            "m1"
        ]
    );
    let no_model = json!({"folder": W, "text": "it's", "endpoint": "e"});
    let job = AgentJob::of(&no_model).unwrap();
    assert_eq!(
        agent_command("/x", &job),
        format!("'/x' 'agent' '{W}' '-p' 'it'\\''s' '--endpoint' 'e'")
    );
}

#[test]
fn an_agent_job_without_an_endpoint_is_refused() {
    let args = json!({"folder": W, "text": "hi"});
    assert_eq!(AgentJob::of(&args).unwrap_err(), "endpoint is needed");
    let blank = json!({"folder": W, "text": "hi", "endpoint": "  "});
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
