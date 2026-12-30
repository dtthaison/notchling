use crate::accounts::codex::store::lane::{
    drop_session_account, read_record, session_account, set_session_account, LaneError,
    DAMAGED_DOC, RECORD_DOC,
};
use crate::store::{doc, put_doc, update_docs, DocChange};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn setup(tag: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("nl-lane-repair-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    Dir(root)
}

fn delete_record(data: &Path) {
    update_docs(data, &[RECORD_DOC], |_| Ok(vec![DocChange::Remove])).unwrap();
    assert_eq!(doc(data, RECORD_DOC).unwrap(), None);
}

fn listed(data: &Path) -> Vec<Value> {
    let text = doc(data, RECORD_DOC).unwrap().unwrap();
    let record: Value = serde_json::from_str(&text).unwrap();
    record["sessions"].as_array().unwrap().clone()
}

fn put_one_wrong_entry(data: &Path, wrong: &Value) -> String {
    let text = json!({
        "version": 1,
        "revision": 7,
        "sessions": [
            {"session": "good", "account": "a"},
            wrong,
            {"session": "last", "account": "b"}
        ]
    })
    .to_string();
    put_doc(data, RECORD_DOC, &text).unwrap();
    text
}

#[test]
fn one_wrong_entry_leaves_the_others_readable_and_only_its_session_unavailable() {
    for (tag, wrong) in [
        (
            "account",
            json!({"session": "bad", "account": 5, "turns": []}),
        ),
        (
            "turns",
            json!({"session": "bad", "account": "a", "turns": "x"}),
        ),
        ("missing", json!({"session": "bad"})),
        ("empty", json!({"session": "bad", "account": ""})),
        (
            "organization",
            json!({"session": "bad", "account": "a", "organization": 1}),
        ),
    ] {
        let dir = setup(tag);
        let data = &dir.0;
        put_one_wrong_entry(data, &wrong);

        assert_eq!(
            session_account(data, "good").unwrap().as_deref(),
            Some("a"),
            "{tag}"
        );
        assert_eq!(session_account(data, "last").unwrap().as_deref(), Some("b"));
        assert_eq!(session_account(data, "none").unwrap(), None);
        assert_eq!(
            session_account(data, "bad").unwrap_err(),
            LaneError::Files,
            "{tag}: never the active account"
        );
        let read = read_record(data);
        assert_eq!(read.sessions.len(), 2, "{tag}");
        assert_eq!(read.revision, 7, "{tag}");
    }
}

#[test]
fn a_rewrite_keeps_the_entry_it_cannot_read_and_a_move_of_that_session_repairs_it() {
    let dir = setup("rewrite");
    let data = &dir.0;
    let wrong = json!({"session": "bad", "account": ["a"], "extra": 3});
    put_one_wrong_entry(data, &wrong);

    set_session_account(data, "good", "c").unwrap();

    assert!(listed(data).contains(&wrong));
    assert_eq!(session_account(data, "bad").unwrap_err(), LaneError::Files);
    assert_eq!(doc(data, DAMAGED_DOC).unwrap(), None);

    let before = doc(data, RECORD_DOC).unwrap().unwrap();
    set_session_account(data, "bad", "b").unwrap();

    assert_eq!(session_account(data, "bad").unwrap().as_deref(), Some("b"));
    assert!(!listed(data).contains(&wrong));
    assert_eq!(
        doc(data, DAMAGED_DOC).unwrap().as_deref(),
        Some(before.as_str())
    );

    put_one_wrong_entry(data, &wrong);
    drop_session_account(data, "bad").unwrap();

    assert_eq!(session_account(data, "bad").unwrap(), None);
    assert_eq!(session_account(data, "good").unwrap().as_deref(), Some("a"));
}

#[test]
fn a_newer_record_is_refused_whatever_its_entries_look_like() {
    let dir = setup("newer");
    let data = &dir.0;
    let newer = json!({"version": 2, "sessions": {"s1": "a"}}).to_string();
    put_doc(data, RECORD_DOC, &newer).unwrap();

    assert_eq!(
        set_session_account(data, "s1", "b").unwrap_err(),
        LaneError::Files
    );

    assert_eq!(
        doc(data, RECORD_DOC).unwrap().as_deref(),
        Some(newer.as_str())
    );
}

#[test]
fn following_the_active_account_after_the_record_is_deleted_answers_a_newer_revision() {
    let dir = setup("deleted");
    let data = &dir.0;
    let sent = set_session_account(data, "one", "a").unwrap();
    delete_record(data);

    let answered = drop_session_account(data, "one").unwrap();

    assert!(answered >= sent, "{answered} after {sent}");
    assert_eq!(read_record(data).revision, answered);
}

#[test]
fn a_revision_is_never_lower_than_one_read_before_even_when_the_clock_went_back() {
    let dir = setup("clock");
    let data = &dir.0;
    let ahead = 9_000_000_000_000_000_u64;
    let text = json!({"version": 1, "revision": ahead, "sessions": [
        {"session": "one", "account": "a"}
    ]});
    put_doc(data, RECORD_DOC, &text.to_string()).unwrap();
    assert_eq!(read_record(data).revision, ahead);
    delete_record(data);

    let followed = drop_session_account(data, "one").unwrap();
    assert!(followed > ahead, "{followed} after {ahead}");

    delete_record(data);
    let moved = set_session_account(data, "one", "b").unwrap();
    assert!(moved > followed, "{moved} after {followed}");

    put_doc(data, RECORD_DOC, "{broken").unwrap();
    let repaired = set_session_account(data, "one", "c").unwrap();
    assert!(repaired > moved, "{repaired} after {moved}");
}

#[test]
fn a_newer_record_with_other_types_is_left_alone() {
    let dir = setup("newer-types");
    let data = &dir.0;
    let text = json!({"version": 2, "revision": "v2", "sessions": {}}).to_string();
    put_doc(data, RECORD_DOC, &text).unwrap();
    assert!(set_session_account(data, "s1", "a").is_err());
    assert_eq!(doc(data, RECORD_DOC).unwrap(), Some(text));
    assert_eq!(doc(data, DAMAGED_DOC).unwrap(), None);
}
