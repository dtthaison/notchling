use super::{checks_here, unknown_for};
use notchling_engine::contract::Tool;
use std::path::Path;

#[test]
fn an_unknown_word_is_named_for_claude_code() {
    let home = Path::new("nonexistent-home-558");
    assert_eq!(
        unknown_for(Tool::Claude, home, "", "/approve c320237"),
        Some("approve".to_string())
    );
}

#[test]
fn known_commands_and_plain_text_pass() {
    let home = Path::new("nonexistent-home-558");
    assert_eq!(unknown_for(Tool::Claude, home, "", "/compact"), None);
    assert_eq!(unknown_for(Tool::Claude, home, "", "hello /approve"), None);
    assert_eq!(
        unknown_for(
            Tool::Claude,
            home,
            "",
            &notchling_engine::control::slash::as_plain_text("/approve c320237", "Not a command:")
        ),
        None
    );
}

#[test]
fn remote_sessions_and_other_config_folders_are_never_checked_on_this_mac() {
    assert!(checks_here(false, None));
    assert!(!checks_here(true, None));
    assert!(!checks_here(false, Some("/lanes/work")));
}

#[test]
fn every_tool_refuses_an_unknown_word_once_its_list_is_known() {
    let home = Path::new("nonexistent-home-558");
    for tool in [Tool::Codex, Tool::Notchling] {
        assert_eq!(
            unknown_for(tool, home, "", "/approve c320237"),
            Some("approve".to_string())
        );
    }
    assert_eq!(
        unknown_for(Tool::Antigravity, home, "", "/approve c320237"),
        None
    );
}
