use super::*;
use crate::limits_ops_tests::TempDir;
use notchling_engine::sessions::names::NameStore;

#[test]
fn rename_is_an_agent_op_that_acts_without_consent() {
    let tmp = TempDir::new("names-spec");
    let group = SessionNames::new(tmp.root());
    assert_eq!(group.spec(ops::SESSION_RENAME), Some(OpSpec::AGENT_ACTS));
    assert_eq!(group.spec(ops::SESSION_DISCARD), None);
}

#[test]
fn rename_saves_a_name_for_any_tool_and_an_empty_one_clears_it() {
    let tmp = TempDir::new("names-op");
    let group = SessionNames::new(tmp.root());
    for id in ["codex:019a", "agy:7f3c", "notchling:a1"] {
        let reply = group
            .rename(&json!({"id": id, "name": "  Tidy\nthe docs "}))
            .expect("renamed");
        assert_eq!(reply["free"], json!(true));
        assert_eq!(reply["session"], json!(id));
        assert_eq!(reply["name"], json!("Tidy the docs"));
    }
    let store = NameStore::new(file(tmp.root()));
    assert_eq!(store.load().get("agy:7f3c"), Some("Tidy the docs"));
    let cleared = group
        .rename(&json!({"id": "agy:7f3c", "name": ""}))
        .expect("cleared");
    assert_eq!(cleared["name"], Value::Null);
    assert_eq!(store.load().get("agy:7f3c"), None);
}

#[test]
fn search_rows_take_the_name_by_their_row_id() {
    let tmp = TempDir::new("names-search");
    let store = NameStore::new(file(tmp.root()));
    store.rename("codex:019a", "Docs pass").expect("codex");
    store.rename("c1a2", "Release").expect("claude");
    let roots = Roots::new(&tmp.path("home"), tmp.root());
    let mut rows = vec![
        json!({"tool": "codex", "session_id": "019a", "title": "Codex 019a"}),
        json!({"tool": "claude", "session_id": "c1a2", "title": "First prompt"}),
        json!({"tool": "agy", "session_id": "9", "title": "Plan"}),
    ];
    titles(&roots, &mut rows);
    assert_eq!(rows[0]["title"], json!("Docs pass"));
    assert_eq!(rows[1]["title"], json!("Release"));
    assert_eq!(rows[2]["title"], json!("Plan"));
    assert_eq!(
        Tool::session_row_ids("agy", "9"),
        vec!["agy:9".to_string(), "9".to_string()]
    );
}

#[test]
fn rename_refuses_a_missing_id_or_name_and_a_long_name() {
    let tmp = TempDir::new("names-bad");
    let group = SessionNames::new(tmp.root());
    assert!(group.rename(&json!({"name": "x"})).is_err());
    assert!(group.rename(&json!({"id": "s1"})).is_err());
    assert!(group
        .rename(&json!({"id": "s1", "name": "x".repeat(201)}))
        .is_err());
    assert_eq!(NameStore::new(file(tmp.root())).load().get("s1"), None);
}
