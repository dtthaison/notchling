use super::*;
use crate::bridge::net::crypto::sha256_hex;

fn new(session: &str, text: &str) -> New {
    New {
        session: session.to_string(),
        tool: Tool::Claude,
        text: text.to_string(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    }
}

fn digest(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

#[test]
fn remove_shown_keeps_a_message_whose_text_changed() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("idle0001", "shown"), 1_000).unwrap();
    store.edit(&row.id, "changed", 2_000).unwrap();
    let (change, _) = store.remove_shown(&row.id, &digest("shown")).unwrap();
    assert_eq!(change, Change::Stale);
    assert!(store.get(&row.id).unwrap().is_some());
    let (change, gone) = store.remove_shown(&row.id, &digest("changed")).unwrap();
    assert_eq!(change, Change::Done);
    assert_eq!(gone.map(|r| r.id), Some(row.id.clone()));
    assert!(store.get(&row.id).unwrap().is_none());
}

#[test]
fn hold_shown_leaves_a_changed_message_unheld() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("idle0001", "shown"), 1_000).unwrap();
    store.edit(&row.id, "changed", 2_000).unwrap();
    let change = store
        .hold_shown(&row.id, &digest("shown"), Some(9_000), 3_000)
        .unwrap();
    assert_eq!(change, Change::Stale);
    assert_eq!(store.get(&row.id).unwrap().unwrap().hold_ms, None);
    let change = store
        .hold_shown(&row.id, &digest("changed"), Some(9_000), 3_000)
        .unwrap();
    assert_eq!(change, Change::Done);
}

#[test]
fn discard_shown_drops_nothing_when_the_queue_moved() {
    let store = OutboxStore::in_memory_for_tests();
    let first = store.insert(&new("idle0001", "one"), 1_000).unwrap();
    let shown = vec![(first.id.clone(), digest("one"))];
    let later = store.insert(&new("idle0001", "two"), 2_000).unwrap();
    assert_eq!(store.discard_shown("idle0001", &shown).unwrap(), None);
    assert_eq!(store.list(Some("idle0001")).unwrap().len(), 2);
    let both = vec![
        (first.id.clone(), digest("one")),
        (later.id.clone(), digest("two")),
    ];
    let gone = store.discard_shown("idle0001", &both).unwrap().unwrap();
    assert_eq!(gone.len(), 2);
    assert!(store.list(Some("idle0001")).unwrap().is_empty());
}
