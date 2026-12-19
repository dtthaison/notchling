use super::*;
use crate::sessions::agent::{sample, AgentTarget};
use crate::sessions::testutil::TempDir;

#[test]
fn a_name_is_trimmed_to_one_line_and_empty_clears() {
    assert_eq!(
        clean("  Fix\nthe   login \t"),
        Ok(Some("Fix the login".into()))
    );
    assert_eq!(clean("   "), Ok(None));
    assert_eq!(clean(&"x".repeat(MAX_CHARS + 1)), Err(NameError::TooLong));
    assert_eq!(clean(&"é".repeat(MAX_CHARS)).map(|n| n.is_some()), Ok(true));
}

#[test]
fn the_title_is_notchlings_name_then_the_tools_then_the_fallback() {
    assert_eq!(title(Some("Mine"), Some("Tool's"), "Codex 1a2b"), "Mine");
    assert_eq!(title(None, Some("Tool's"), "Codex 1a2b"), "Tool's");
    assert_eq!(title(Some(" "), Some(""), "Codex 1a2b"), "Codex 1a2b");
}

#[test]
fn set_saves_and_an_empty_name_forgets() {
    let mut names = Names::default();
    assert_eq!(names.set("codex:1", "Plan"), Ok(Some("Plan".into())));
    assert_eq!(names.get("codex:1"), Some("Plan"));
    assert_eq!(names.set("codex:1", ""), Ok(None));
    assert_eq!(names.get("codex:1"), None);
    assert_eq!(names.set(" ", "x"), Err(NameError::NoId));
}

#[test]
fn a_name_follows_a_session_continued_under_a_new_id() {
    let mut names = Names::default();
    names.set("old", "Release notes").ok();
    assert_eq!(names.lookup("new", &["old".into()]), Some("Release notes"));
    assert!(names.carry(&[("old".into(), "new".into())]));
    assert_eq!(names.get("new"), Some("Release notes"));
    names.set("new", "Renamed again").ok();
    assert!(!names.carry(&[("old".into(), "new".into())]));
    assert_eq!(names.get("new"), Some("Renamed again"));
}

#[test]
fn apply_renames_rows_by_id_or_their_earlier_session() {
    let mut names = Names::default();
    names.set("abc", "Kept name").ok();
    let mut resumed = sample(AgentTarget::Job("j1".into()), None);
    resumed.id = "j1".into();
    resumed.resume_session_id = Some("abc".into());
    let mut other = sample(AgentTarget::Job("j2".into()), None);
    other.id = "j2".into();
    let mut rows = vec![resumed, other];
    apply(&names, &mut rows);
    assert_eq!(rows[0].name, "Kept name");
    assert_eq!(rows[1].name, "n");
}

#[test]
fn the_store_keeps_names_across_loads() {
    let tmp = TempDir::new("session-names");
    let store = NameStore::new(tmp.path("daemon/session-names.json"));
    assert_eq!(store.load(), Names::default());
    assert_eq!(
        store.rename("agy:9", "Docs pass"),
        Ok(Some("Docs pass".into()))
    );
    assert_eq!(store.load().get("agy:9"), Some("Docs pass"));
    assert_eq!(store.rename("agy:9", ""), Ok(None));
    assert_eq!(store.load().get("agy:9"), None);
}

#[test]
fn a_store_that_cannot_be_read_is_empty() {
    let tmp = TempDir::new("session-names-bad");
    let file = tmp.write("daemon/session-names.json", "{not json");
    assert_eq!(NameStore::new(file).load(), Names::default());
}
