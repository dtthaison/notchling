use super::{SessionAction, Tool};

#[test]
fn only_claude_code_renames_with_a_slash_command() {
    assert_eq!(
        SessionAction::Rename.slash_command(Tool::Claude),
        Some("/rename")
    );
    for tool in [Tool::Codex, Tool::Antigravity, Tool::Notchling] {
        assert_eq!(SessionAction::Rename.slash_command(tool), None, "{tool:?}");
    }
    for action in SessionAction::ALL {
        if action != SessionAction::Rename {
            assert_eq!(action.slash_command(Tool::Claude), None, "{action:?}");
        }
    }
}

#[test]
fn a_sessions_row_ids_carry_its_tools_prefix_first() {
    assert_eq!(
        Tool::session_row_ids("codex", "019a"),
        vec!["codex:019a".to_string(), "019a".to_string()]
    );
    for key in ["agy", "antigravity"] {
        assert_eq!(
            Tool::session_row_ids(key, "7f"),
            vec!["agy:7f".to_string(), "7f".to_string()],
            "{key}"
        );
    }
    assert_eq!(
        Tool::session_row_ids("notchling", "a1"),
        vec!["notchling:a1".to_string(), "a1".to_string()]
    );
    assert_eq!(
        Tool::session_row_ids("claude", "aa11bb22"),
        vec!["aa11bb22"]
    );
    assert_eq!(Tool::session_row_ids("", "aa11bb22"), vec!["aa11bb22"]);
    assert_eq!(
        Tool::session_row_ids("codex", "codex:019a"),
        vec!["codex:019a"]
    );
}
