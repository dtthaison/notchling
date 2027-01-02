use super::*;
use crate::bridge::net::crypto::sha256_hex;
use crate::transcript::sent::Seen;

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
fn requeue_shown_leaves_a_message_whose_text_changed() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("idle0001", "shown"), 1_000).unwrap();
    store.run_sql_for_tests(&format!(
        "UPDATE outbox SET state = 'unsure', text = 'changed' WHERE id = '{}'",
        row.id
    ));
    let change = store
        .requeue_shown(&row.id, &digest("shown"), State::Unsure, false, 2_000)
        .unwrap();
    assert_eq!(change, Change::Stale);
    assert_eq!(store.get(&row.id).unwrap().unwrap().state, State::Unsure);
    let change = store
        .requeue_shown(&row.id, &digest("changed"), State::Unsure, false, 2_000)
        .unwrap();
    assert_eq!(change, Change::Done);
    assert_eq!(store.get(&row.id).unwrap().unwrap().state, State::Queued);
}

#[test]
fn requeue_shown_keeps_what_the_try_left_to_look_for() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("idle0001", "shown"), 1_000).unwrap();
    store.take(&row.id, 2_000).unwrap().unwrap();
    let anchor = Anchor {
        file: Some("/p/a.jsonl".into()),
        slack_ms: 2_000,
    };
    let seen = Seen {
        enqueued: 1,
        taken: 3,
    };
    store.set_baseline(&row.id, seen, Some(&anchor)).unwrap();
    store
        .set_state(
            &row.id,
            &[State::Sending],
            State::Unsure,
            Some(Why::NotFound),
            None,
            3_000,
        )
        .unwrap();
    let change = store
        .requeue_shown(&row.id, &digest("shown"), State::Unsure, false, 4_000)
        .unwrap();
    assert_eq!(change, Change::Done);
    let now = store.get(&row.id).unwrap().unwrap();
    assert_eq!((now.state, now.tries), (State::Queued, 1));
    assert_eq!(now.attempt_ms, Some(2_000));
    assert_eq!((now.seen_before, now.queued_before), (Some(3), Some(1)));
    assert_eq!(now.anchor, Some(anchor));
}

#[test]
fn forget_by_drops_only_the_sender() {
    let store = OutboxStore::in_memory_for_tests();
    let mut spoken = new("idle0001", "hi");
    spoken.options = Some(serde_json::json!({"by": "s1", "delivery": "queue"}));
    let row = store.insert(&spoken, 1_000).unwrap();
    store.forget_by(&row.id).unwrap();
    let options = store.get(&row.id).unwrap().unwrap().options;
    assert_eq!(options, Some(serde_json::json!({"delivery": "queue"})));
    let mut only = new("idle0001", "two");
    only.options = Some(serde_json::json!({"by": "s1"}));
    let row = store.insert(&only, 2_000).unwrap();
    store.forget_by(&row.id).unwrap();
    assert_eq!(store.get(&row.id).unwrap().unwrap().options, None);
}

#[test]
fn a_row_whose_owner_changed_counts_as_moved() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("idle0001", "hi"), 1_000).unwrap();
    store.set_grant(&row.id, "g1").unwrap();
    let tagged = store.get(&row.id).unwrap().unwrap();
    assert_eq!(tagged.options, Some(serde_json::json!({"grant": "g1"})));
    assert_eq!(store.remove_unmoved(&row).unwrap(), Change::Stale);
    store.forget_by(&row.id).unwrap();
    assert_eq!(store.remove_unmoved(&tagged).unwrap(), Change::Stale);
    assert_eq!(store.remove_unmoved(&row).unwrap(), Change::Done);
}

#[test]
fn discard_rows_drops_nothing_when_the_words_of_one_changed() {
    let store = OutboxStore::in_memory_for_tests();
    let first = store.insert(&new("idle0001", "one"), 1_000).unwrap();
    let later = store.insert(&new("idle0001", "two"), 2_000).unwrap();
    let shown = [&first, &later].map(|row| (row.id.clone(), row.digest()));
    store.edit(&later.id, "changed", 3_000).unwrap();
    assert_eq!(store.discard_rows(&shown).unwrap(), None);
    assert_eq!(store.list(Some("idle0001")).unwrap().len(), 2);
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
