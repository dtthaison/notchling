use crate::contract::{Tool, ToolCommands};
use crate::control::slash::{all, built_ins, unknown_word, SlashCommand};
use crate::sessions::testutil::TempDir;

fn list() -> Vec<SlashCommand> {
    built_ins()
}

#[test]
fn a_word_that_is_no_command_of_the_tool_is_unknown() {
    assert_eq!(
        unknown_word("/approve c320237", &list()),
        Some("approve".to_string())
    );
    assert_eq!(unknown_word("  /Approve", &list()), Some("Approve".into()));
}

#[test]
fn built_in_and_cased_words_are_known() {
    assert_eq!(unknown_word("/compact", &list()), None);
    assert_eq!(unknown_word("/COMPACT now", &list()), None);
    assert_eq!(unknown_word("/model opus", &list()), None);
}

#[test]
fn a_plugin_command_is_known_by_its_short_name_too() {
    let mut commands = list();
    commands.push(SlashCommand {
        name: "pstack:ship".into(),
        description: String::new(),
        argument_hint: None,
    });
    assert_eq!(unknown_word("/pstack:ship now", &commands), None);
    assert_eq!(unknown_word("/ship", &commands), None);
}

#[test]
fn text_that_is_not_a_slash_word_is_never_checked() {
    for text in ["hello", "/", "/Users/me/file.rs", "fix /approve", "/a;b"] {
        assert_eq!(unknown_word(text, &list()), None, "{text}");
    }
}

#[test]
fn a_project_command_found_on_disk_is_known() {
    let dir = TempDir::new("slash-558");
    let commands = dir.path("proj/.claude/commands");
    std::fs::create_dir_all(&commands).expect("dir");
    std::fs::write(commands.join("approve.md"), "Approve the pull request").expect("file");
    let cwd = dir.path("proj");
    let home = dir.path("home");
    let all = Tool::Claude
        .slash_commands(&home, &cwd.to_string_lossy())
        .expect("claude lists commands");
    assert_eq!(unknown_word("/approve c320237", &all), None);
    let bare = Tool::Claude
        .slash_commands(&home, "")
        .expect("claude lists commands");
    assert_eq!(
        unknown_word("/approve c320237", &bare),
        Some("approve".into())
    );
}

#[test]
fn every_tool_holds_an_unknown_word_except_before_its_list_is_known() {
    let home = std::path::Path::new("nope");
    for tool in [Tool::Claude, Tool::Codex, Tool::Notchling] {
        let listed = tool
            .slash_commands(home, "")
            .unwrap_or_else(|| panic!("{}", tool.name()));
        assert_eq!(
            unknown_word("/approve c320237", &listed),
            Some("approve".into()),
            "{}",
            tool.name()
        );
    }
    assert!(Tool::Antigravity.slash_commands(home, "").is_none());
}

#[test]
fn an_mcp_prompt_word_is_always_known() {
    assert_eq!(unknown_word("/mcp__github__review 12", &list()), None);
    assert_eq!(unknown_word("/MCP__x__y", &list()), None);
}

#[test]
fn a_skill_in_a_nested_folder_counts_by_its_name_or_its_folder() {
    let dir = TempDir::new("slash-558-nested");
    let home = dir.path("home");
    let named = home.join(".claude/skills/synced/abc123/ship-it");
    let bare = home.join(".claude/skills/synced/abc123/deploy-now");
    std::fs::create_dir_all(&named).expect("dir");
    std::fs::create_dir_all(&bare).expect("dir");
    std::fs::write(
        named.join("SKILL.md"),
        "---\nname: shipper\ndescription: Ship it.\n---\nbody",
    )
    .expect("file");
    std::fs::write(bare.join("SKILL.md"), "no front matter").expect("file");
    let all = all(&home, "");
    assert_eq!(unknown_word("/shipper", &all), None);
    assert_eq!(unknown_word("/deploy-now", &all), None);
    assert_eq!(unknown_word("/ship-it", &all), Some("ship-it".into()));
    assert_eq!(unknown_word("/abc123", &all), Some("abc123".into()));
}
