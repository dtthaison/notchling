use super::*;
use crate::limits_ops_tests::TempDir;
use notchling_engine::settings::Settings;
use serde_json::json;

#[test]
fn commands_are_checked_only_for_local_sessions_on_the_main_config_folder() {
    assert!(commands_are_here(false, None));
    assert!(!commands_are_here(true, None));
    assert!(!commands_are_here(false, Some("/lanes/work")));
    assert!(!commands_are_here(true, Some("/lanes/work")));
}

#[test]
fn the_defaults_come_from_the_settings_beside_the_endpoints_file() {
    let tmp = TempDir::new("live-defaults");
    let mut settings = Settings::open(&tmp.path("settings.json")).unwrap();
    settings.set("agentDefaultEndpoint", json!("gpu")).unwrap();
    settings.set("agentDefaultMode", json!("edits")).unwrap();
    let got = defaults_beside(Some(&tmp.path("agent-endpoints.json")));
    assert_eq!(got.endpoint.as_deref(), Some("gpu"));
    assert_eq!(got.mode.as_deref(), Some("edits"));
    assert_eq!(defaults_beside(None), Defaults::default());
}

#[cfg(unix)]
#[test]
fn a_folder_is_named_by_where_its_links_lead() {
    let tmp = TempDir::new("live-real-folder");
    std::fs::create_dir_all(tmp.path("one")).unwrap();
    std::fs::create_dir_all(tmp.path("two")).unwrap();
    std::fs::write(tmp.path("file"), "x").unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_string();
    let one = std::fs::canonicalize(tmp.path("one")).unwrap();
    let two = std::fs::canonicalize(tmp.path("two")).unwrap();
    let link = tmp.path("link");
    std::os::unix::fs::symlink(&one, &link).unwrap();
    assert_eq!(resolved(&text(&one)), Some(text(&one)));
    assert_eq!(resolved(&text(&link)), Some(text(&one)));
    std::fs::remove_dir(&one).unwrap();
    assert_eq!(resolved(&text(&link)), None, "it leads nowhere");
    std::os::unix::fs::symlink(&two, &one).unwrap();
    assert_eq!(
        resolved(&text(&one)),
        Some(text(&two)),
        "it leads elsewhere"
    );
    assert_eq!(resolved(&text(&tmp.path("file"))), None);
}

#[test]
fn a_session_on_an_added_account_lists_the_commands_of_its_config_folder() {
    let tmp = TempDir::new("live-lane-commands");
    for file in [
        "lane/commands/lane-only.md",
        "home/.claude/commands/main-only.md",
    ] {
        let path = tmp.path(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "body\n").unwrap();
    }
    let target = Target {
        id: "0a1b2c3d".to_string(),
        tool: "claude",
        folder: tmp.path("work").to_string_lossy().into_owned(),
        name: "api".to_string(),
        remote: false,
        state: TargetState::Running,
        also: Vec::new(),
    };
    let lane = tmp.path("lane").to_string_lossy().into_owned();
    let listed = commands_of(&target, Some(&lane), &tmp.path("home"), None, None)
        .expect("listed from this Mac")
        .expect("loaded");
    let has = |name: &str| listed.iter().any(|c| c.name == name);
    assert!(has("lane-only"));
    assert!(!has("main-only"));
}

#[path = "who_stopped_live_tests.rs"]
mod who_stopped_live;
#[path = "who_stopped_review_tests.rs"]
mod who_stopped_review;
