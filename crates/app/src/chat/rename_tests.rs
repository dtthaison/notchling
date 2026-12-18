use super::*;
use notchling_engine::sessions::{AgentGroup, AgentTarget};

fn agent(id: &str, name: &str) -> Agent {
    Agent {
        id: id.into(),
        name: name.into(),
        project: "api".into(),
        cwd: "/srv/api".into(),
        group: AgentGroup::Completed,
        label: "Idle".into(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Job(id.into()),
        suggested_reply: None,
        transcript_path: None,
        host: String::new(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

#[test]
fn the_native_rename_is_a_slash_command_with_the_cleaned_name() {
    assert_eq!(
        native_command(Tool::Claude, "  Fix\nlogin "),
        Some("/rename Fix login".into())
    );
    assert_eq!(native_command(Tool::Claude, "   "), None);
}

#[test]
fn tools_without_a_rename_command_get_no_native_rename() {
    for tool in [Tool::Codex, Tool::Antigravity, Tool::Notchling] {
        assert_eq!(native_command(tool, "Docs pass"), None, "{tool:?}");
    }
}

#[test]
fn notchlings_name_wins_over_the_tools_title_for_any_tool() {
    let dir = std::env::temp_dir().join(format!("nl-rename-{}", std::process::id()));
    let store = NameStore::new(file(&dir));
    store.rename("codex:019a", "Docs pass").expect("saved");
    store.rename("agy:7f", "Plan").expect("saved");
    let mut rows = vec![
        agent("codex:019a", "Codex 019a"),
        agent("agy:7f", "Untitled"),
        agent("notchling:a1", "Fix tests"),
    ];
    overlay(&dir, &mut rows);
    assert_eq!(rows[0].name, "Docs pass");
    assert_eq!(rows[1].name, "Plan");
    assert_eq!(rows[2].name, "Fix tests");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_names_file_leaves_every_title_as_it_was() {
    let dir = std::env::temp_dir().join(format!("nl-rename-none-{}", std::process::id()));
    let mut rows = vec![agent("codex:1", "Codex 1")];
    overlay(&dir, &mut rows);
    assert_eq!(rows[0].name, "Codex 1");
}
