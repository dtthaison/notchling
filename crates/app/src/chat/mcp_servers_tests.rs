use super::*;
use serde_json::json;

fn reply() -> Value {
    json!({"servers": [
        {"name": "notion", "scope": "local", "kind": "http", "summary": "mcp.notion.com", "state": "needs_sign_in", "reason": ""},
        {"name": "docs", "scope": "user", "kind": "stdio", "summary": "npx docs", "state": "connected", "reason": null},
        {"name": "old", "scope": "project", "kind": "http", "summary": "x", "state": "failed", "reason": "Connection refused"},
        {"name": "team", "scope": "project", "kind": "stdio", "summary": "y", "state": "pending_approval", "reason": ""}
    ]})
}

#[test]
fn rows_get_a_dot_for_each_state() {
    let lines = lines_of(&reply());
    let dots: Vec<Dot> = lines.iter().map(|l| l.dot).collect();
    assert_eq!(
        dots,
        [Dot::NeedsSignIn, Dot::Connected, Dot::Failed, Dot::Pending]
    );
    assert!(lines[0].can_sign_in());
    assert!(!lines[1].can_sign_in());
    assert_eq!(Dot::of("not_checked"), Dot::Unknown);
    assert_eq!(lines[2].reason, "Connection refused");
}

#[test]
fn a_remove_request_names_the_scope_and_folder() {
    let lines = lines_of(&reply());
    let request = remove_request(&lines[1], "/work/app");
    assert_eq!(request.op, "claude.mcp.remove");
    assert_eq!(
        request.args,
        json!({"name": "docs", "project": "/work/app", "scope": "user"})
    );
    assert_eq!(list_request("/w").args, json!({"project": "/w"}));
}

#[test]
fn the_state_loads_once_per_folder_until_marked_stale() {
    let mut s = State::default();
    assert!(!s.wants(None));
    assert!(s.wants(Some("/a")));
    s.begin("/a");
    assert!(!s.wants(Some("/a")));
    s.arrived("/a", s.generation, Ok(reply()));
    assert_eq!(s.lines.len(), 4);
    assert!(!s.wants(Some("/a")));
    assert!(s.wants(Some("/b")));
    s.stale = true;
    assert!(s.wants(Some("/a")));
}

#[test]
fn a_late_reply_for_another_folder_is_dropped_and_a_failure_is_not_retried() {
    let mut s = State::default();
    s.begin("/a");
    s.begin("/b");
    s.arrived("/a", s.generation, Ok(reply()));
    assert!(s.lines.is_empty());
    s.arrived("/b", s.generation, Err("no".into()));
    assert_eq!(s.phase, Phase::Failed);
    assert!(!s.wants(Some("/b")));
    assert_eq!(
        s.section().note.as_deref(),
        Some("Couldn’t read the MCP servers.")
    );
}

#[test]
fn the_section_says_when_there_is_nothing() {
    let mut s = State::default();
    s.begin("/a");
    assert_eq!(s.section().note.as_deref(), Some("Reading MCP servers…"));
    s.arrived("/a", s.generation, Ok(json!({"servers": []})));
    assert_eq!(s.section().note.as_deref(), Some("No MCP servers."));
    assert_eq!(s.section().title, "MCP Servers");
}

#[test]
fn a_failed_read_shows_no_servers_and_acts_on_none() {
    let mut s = State::default();
    s.begin("/a");
    s.arrived("/a", s.generation, Ok(reply()));
    assert!(s.owned(Some("/a"), "notion", Some("local")).is_some());
    s.stale = true;
    s.begin("/a");
    s.arrived("/a", s.generation, Err("slow".into()));
    assert!(s.section().lines.is_empty());
    assert!(s.owned(Some("/a"), "notion", Some("local")).is_none());
}

#[test]
fn sign_in_and_remove_only_reach_lines_of_the_selected_folder() {
    let mut s = State::default();
    s.begin("/a");
    s.arrived("/a", s.generation, Ok(reply()));
    assert!(s.owned(Some("/a"), "notion", Some("local")).is_some());
    assert!(s.owned(Some("/a"), "notion", Some("user")).is_none());
    assert!(s.owned(Some("/b"), "notion", Some("local")).is_none());
    assert!(s.owned(None, "notion", Some("local")).is_none());
    s.begin("/b");
    s.arrived("/a", s.generation, Ok(reply()));
    assert!(s.owned(Some("/a"), "notion", Some("local")).is_none());
    assert!(s.owned(Some("/b"), "notion", Some("local")).is_none());
}

#[test]
fn switching_to_a_folder_whose_read_fails_never_shows_the_other_folders_servers() {
    let mut s = State::default();
    s.begin("/a");
    s.arrived("/a", s.generation, Ok(reply()));
    assert!(!s.section().lines.is_empty());
    assert!(s.wants(Some("/b")));
    s.begin("/b");
    assert!(s.section().lines.is_empty());
    s.arrived("/b", s.generation, Err("slow".into()));
    let section = s.section();
    assert!(section.lines.is_empty());
    assert!(section.note.is_some());
    assert!(section.retry);
    assert!(s.owned(Some("/b"), "notion", Some("local")).is_none());
    assert!(s.owned(Some("/a"), "notion", Some("local")).is_none());
}

#[test]
fn retry_asks_again_for_the_same_folder() {
    let mut s = State::default();
    s.begin("/a");
    s.arrived("/a", s.generation, Err("slow".into()));
    assert!(!s.wants(Some("/a")));
    s.stale = true;
    assert!(s.wants(Some("/a")));
    s.begin("/a");
    assert!(!s.section().retry);
}

#[test]
fn a_new_folders_read_starts_at_once_while_the_old_one_is_still_running() {
    let mut s = State::default();
    s.begin("/a");
    assert_eq!(s.phase, Phase::Loading);
    assert!(s.wants(Some("/b")));
    assert!(!s.wants(Some("/a")));
    s.begin("/b");
    assert_eq!(s.folder.as_deref(), Some("/b"));
    assert_eq!(s.section().note.as_deref(), Some("Reading MCP servers…"));
}

#[test]
fn a_late_reply_for_a_folder_read_again_since_is_dropped() {
    let mut s = State::default();
    let first = s.begin("/a");
    s.begin("/b");
    let third = s.begin("/a");
    assert_ne!(first, third);
    s.arrived("/a", first, Ok(reply()));
    assert_eq!(s.phase, Phase::Loading);
    assert!(s.lines.is_empty());
    s.arrived("/a", third, Ok(json!({"servers": []})));
    assert_eq!(s.phase, Phase::Ready);
    assert!(s.lines.is_empty());
    s.arrived("/a", first, Ok(reply()));
    assert!(s.lines.is_empty());
}

#[test]
fn rows_stay_actionable_while_the_same_folder_is_read_again() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();
    let mut s = State::default();
    s.begin(dir);
    s.arrived(dir, s.generation, Ok(reply()));
    s.stale = true;
    s.begin(dir);
    assert_eq!(s.phase, Phase::Loading);
    assert!(!s.section().lines.is_empty());
    assert!(s.owned(Some(dir), "notion", Some("local")).is_some());
    assert!(s.target(Some(dir), "notion", Some("local")).is_some());
    s.begin("/other");
    assert!(s.owned(Some(dir), "notion", Some("local")).is_none());
    assert!(s.owned(Some("/other"), "notion", Some("local")).is_none());
}

#[test]
fn remove_needs_a_folder_that_exists_too() {
    let gone = "/no/such/folder/357";
    let mut s = State::default();
    s.begin(gone);
    s.arrived(gone, s.generation, Ok(reply()));
    let line = s.lines[1].clone();
    assert!(s.remove_for(Some(gone), &line).is_none());
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();
    let mut s = State::default();
    s.begin(dir);
    s.arrived(dir, s.generation, Ok(reply()));
    let line = s.lines[1].clone();
    assert!(s.remove_for(Some(dir), &line).is_some());
    assert!(s.remove_for(Some("/elsewhere"), &line).is_none());
}

#[test]
fn sign_in_needs_a_folder_that_exists() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();
    let mut s = State::default();
    s.begin(dir);
    s.arrived(dir, s.generation, Ok(reply()));
    let found = s.target(Some(dir), "notion", Some("local"));
    assert_eq!(
        found.map(|(l, f)| (l.name, f)),
        Some(("notion".to_owned(), dir.to_owned()))
    );
    assert!(s.target(Some(dir), "notion", Some("user")).is_none());
    let gone = "/no/such/folder/357";
    let mut s = State::default();
    s.begin(gone);
    s.arrived(gone, s.generation, Ok(reply()));
    assert!(s.owned(Some(gone), "notion", Some("local")).is_some());
    assert!(s.target(Some(gone), "notion", Some("local")).is_none());
    assert!(s.target(None, "notion", Some("local")).is_none());
}
