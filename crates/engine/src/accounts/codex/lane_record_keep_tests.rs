use crate::accounts::codex::store::lane::{set_session_account, RECORD_DOC};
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
    let root = std::env::temp_dir().join(format!("nl-lane-keep-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    Dir(root)
}

fn record(data: &Path) -> Value {
    serde_json::from_str(&crate::store::doc(data, RECORD_DOC).unwrap().unwrap()).unwrap()
}

fn entry(data: &Path, session: &str) -> Value {
    record(data)["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["session"] == session)
        .unwrap()
        .clone()
}

#[test]
fn a_rewrite_keeps_the_fields_it_does_not_know() {
    let dir = setup("unknown");
    let data = dir.0.clone();
    let old = json!({
        "version": 1,
        "later": "kept",
        "sessions": [
            {"session": "one", "account": "a", "organization": "acme", "extra": 7},
            {"session": "two", "account": "b", "extra": [1]}
        ]
    });
    crate::store::put_doc(&data, RECORD_DOC, &old.to_string()).unwrap();

    set_session_account(&data, "one", "a").unwrap();

    assert_eq!(record(&data)["later"], "kept");
    assert_eq!(entry(&data, "one")["organization"], "acme");
    assert_eq!(entry(&data, "one")["extra"], 7);
    assert_eq!(entry(&data, "two")["extra"], json!([1]));
    assert!(entry(&data, "two").get("organization").is_none());

    set_session_account(&data, "one", "c").unwrap();

    assert!(entry(&data, "one").get("organization").is_none());
    assert_eq!(entry(&data, "one")["extra"], 7);
}

#[test]
fn every_write_raises_the_records_revision_even_after_damage() {
    let dir = setup("revision");
    let data = dir.0.clone();
    let revision = || record(&data)["revision"].as_u64().expect("revision");

    set_session_account(&data, "one", "a").unwrap();
    let first = revision();
    set_session_account(&data, "one", "b").unwrap();
    let second = revision();
    crate::store::put_doc(&data, RECORD_DOC, "{broken").unwrap();
    set_session_account(&data, "one", "c").unwrap();

    assert!(second > first, "{second} after {first}");
    assert!(revision() > second);
}
