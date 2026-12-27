use super::*;
use crate::sessions::fresh::ProcessId;
use crate::sessions::testutil::TempDir;
use crate::store;
use crate::transcript::sent::Seen;

fn new(tool: Tool, text: &str) -> New {
    New {
        session: "s".to_string(),
        tool,
        text: text.to_string(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    }
}

fn row(store: &OutboxStore, id: &str) -> Row {
    store.get(id).unwrap().unwrap()
}

fn unsure(store: &OutboxStore, tool: Tool, why: Why, at: i64) -> Row {
    let id = store.insert(&new(tool, "hi"), at).unwrap().id;
    let taken = store.take(&id, at + 1).unwrap().unwrap();
    let anchor = Anchor {
        file: Some("/t/one.jsonl".to_string()),
        slack_ms: 2_000,
    };
    let seen = Seen {
        taken: 3,
        enqueued: 2,
    };
    store.set_baseline(&id, seen, Some(&anchor)).unwrap();
    let process = ProcessId {
        pid: 7,
        start: Some(70),
    };
    assert!(store.set_held_by(&taken, process).unwrap());
    let (from, to) = (&[State::Sending][..], State::Unsure);
    assert!(store
        .set_state(&id, from, to, Some(why), None, at + 2)
        .unwrap());
    row(store, &id)
}

fn retry(store: &OutboxStore, id: &str, at: i64) -> Row {
    let done = store.requeue(id, &[State::Unsure], false, at);
    assert_eq!(done, Ok(Change::Done));
    row(store, id)
}

fn evidence(row: &Row) -> [Option<i64>; 3] {
    [row.attempt_ms, row.seen_before, row.queued_before]
}

#[test]
fn a_retried_message_keeps_what_finds_its_first_copy_through_every_later_try() {
    let store = OutboxStore::in_memory_for_tests();
    let first = unsure(&store, Tool::Claude, Why::Restart, 10);
    let queued = retry(&store, &first.id, 20);
    let earlier = queued.earlier.clone().unwrap();
    assert_eq!((earlier.why, earlier.attempt_ms), (Why::Restart, Some(11)));
    let kept = |what: &str| {
        let now = row(&store, &first.id).earlier;
        assert_eq!(now.as_ref(), Some(&earlier), "{what}");
    };
    store.take(&first.id, 30).unwrap().unwrap();
    kept("a new try");
    store.untake(&first.id, false, 1, 31).unwrap();
    kept("pulled back");
    let before = row(&store, &first.id);
    store.take(&first.id, 32).unwrap().unwrap();
    store.put_back(&before, false, 33).unwrap();
    kept("put back");
    let from = [State::Queued, State::Waiting];
    let stopped = store.set_state(&first.id, &from, State::Stopped, None, None, 34);
    assert!(stopped.unwrap());
    store
        .restart(&first.id, &[State::Stopped], false, 35)
        .unwrap();
    kept("resumed");
    let waits = row(&store, &first.id);
    assert_eq!(evidence(&waits), [None, None, None]);
    assert!(store.back_to_unsure(&waits, 40).unwrap());
    let again = row(&store, &first.id);
    assert_eq!(
        (again.state, again.why),
        (State::Unsure, Some(Why::Restart))
    );
    assert_eq!(evidence(&again), evidence(&first));
    assert_eq!((again.anchor, again.held_by), (first.anchor, first.held_by));
}

#[test]
fn a_second_unsure_try_is_looked_for_from_the_first_one_on() {
    let store = OutboxStore::in_memory_for_tests();
    let first = unsure(&store, Tool::Claude, Why::Restart, 10);
    retry(&store, &first.id, 20);
    store.take(&first.id, 30).unwrap().unwrap();
    let (from, why) = (&[State::Sending][..], Some(Why::NotFound));
    store
        .set_state(&first.id, from, State::Unsure, why, None, 31)
        .unwrap();
    let earlier = retry(&store, &first.id, 40).earlier.unwrap();
    assert_eq!((earlier.why, earlier.attempt_ms), (Why::NotFound, Some(11)));
    assert_eq!(earlier.held_by, None, "the process of the last try");
}

#[test]
fn a_message_that_surely_did_not_go_in_keeps_no_earlier_copy() {
    let store = OutboxStore::in_memory_for_tests();
    let lost = unsure(&store, Tool::Claude, Why::Lost, 10);
    let hosted = unsure(&store, Tool::Notchling, Why::Restart, 20);
    for id in [lost.id, hosted.id] {
        assert_eq!(retry(&store, &id, 30).earlier, None);
    }
}

#[test]
fn a_message_with_an_earlier_copy_is_neither_removed_nor_edited_nor_joined() {
    let store = OutboxStore::in_memory_for_tests();
    let id = unsure(&store, Tool::Claude, Why::NotFound, 10).id;
    let next = store.insert(&new(Tool::Claude, "next"), 15).unwrap().id;
    let queued = retry(&store, &id, 20);
    assert_eq!(store.remove(&id), Ok((Change::Busy, None)));
    assert_eq!(store.remove_words(&id, "hi"), Ok((Change::Busy, None)));
    assert_eq!(store.edit(&id, "other", 21), Ok(Change::Busy));
    store.take(&id, 22).unwrap().unwrap();
    assert_eq!(store.join_behind(&id, 22), Ok(Vec::new()));
    assert_eq!(row(&store, &next).text, "next");
    store.untake(&id, false, 1, 23).unwrap();
    assert!(!store.forget_earlier(&queued).unwrap(), "it moved on");
    assert!(store.forget_earlier(&row(&store, &id)).unwrap());
    assert_eq!(store.edit(&id, "other", 24), Ok(Change::Done));
}

#[test]
fn a_database_from_before_the_earlier_copy_gets_the_column_and_keeps_its_rows() {
    let tmp = TempDir::new("outbox-v26");
    let dir = tmp.path("data");
    let kept = {
        let store = OutboxStore::open(&dir).unwrap();
        unsure(&store, Tool::Claude, Why::Restart, 10)
    };
    {
        let db = rusqlite::Connection::open(store::db_path(&dir)).unwrap();
        db.execute_batch("ALTER TABLE outbox DROP COLUMN earlier; PRAGMA user_version = 26;")
            .unwrap();
    }
    let outbox = OutboxStore::open(&dir).unwrap();
    assert_eq!(row(&outbox, &kept.id), kept);
    assert!(retry(&outbox, &kept.id, 20).earlier.is_some());
    let version: i64 = store::open(&dir)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, crate::store::SCHEMA);
}

#[test]
fn a_message_put_back_to_unsure_steps_aside_after_the_usual_time() {
    for tool in [Tool::Claude, Tool::Codex, Tool::Antigravity] {
        let store = OutboxStore::in_memory_for_tests();
        let id = unsure(&store, tool, Why::NotFound, 10).id;
        let queued = retry(&store, &id, 20);
        assert!(store.back_to_unsure(&queued, 1_000).unwrap());
        let again = row(&store, &id);
        let planned = Some(1_000 + UNSURE_HOLD_MS);
        assert_eq!(again.aside_at_ms, planned, "{tool:?}");
    }
}

#[test]
fn a_message_put_back_to_unsure_behind_another_unsure_one_holds_as_any_second_in_a_row() {
    let store = OutboxStore::in_memory_for_tests();
    unsure(&store, Tool::Claude, Why::NotFound, 10);
    let second = unsure(&store, Tool::Claude, Why::NotFound, 20);
    assert_eq!(second.aside_at_ms, None);
    let queued = retry(&store, &second.id, 30);
    assert!(store.back_to_unsure(&queued, 1_000).unwrap());
    assert_eq!(row(&store, &second.id).aside_at_ms, None);
}

#[test]
fn a_message_shown_to_the_one_who_removes_it_stays_while_its_earlier_copy_may_be_in() {
    let store = OutboxStore::in_memory_for_tests();
    let id = unsure(&store, Tool::Codex, Why::NotFound, 10).id;
    let queued = retry(&store, &id, 20);
    assert_eq!(store.remove_unmoved(&queued), Ok(Change::Busy));
    assert!(store.back_to_unsure(&queued, 30).unwrap());
    let again = row(&store, &id);
    assert_eq!(store.remove_unmoved(&again), Ok(Change::Done));
}
