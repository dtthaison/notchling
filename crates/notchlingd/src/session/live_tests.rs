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
