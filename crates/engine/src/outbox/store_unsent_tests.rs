use super::*;
use crate::sessions::fresh::ProcessId;
use crate::sessions::testutil::TempDir;
use crate::store;

fn new(text: &str) -> New {
    New {
        session: "s".to_string(),
        tool: Tool::Claude,
        text: text.to_string(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    }
}

fn unsent(store: &OutboxStore, id: &str) -> bool {
    store.get(id).unwrap().unwrap().unsent
}

fn ignored(store: &OutboxStore, text: &str) -> String {
    let id = store.insert(&new(text), 1).unwrap().id;
    store.take(&id, 2).unwrap().unwrap();
    assert!(store.set_unsent(&id, true).unwrap());
    let (from, to) = (&[State::Sending][..], State::Waiting);
    assert!(store
        .set_state(&id, from, to, Some(Why::Retry), Some(3), 3)
        .unwrap());
    id
}

#[test]
fn the_mark_stays_while_the_row_waits_or_sends_and_goes_when_it_settles() {
    let store = OutboxStore::in_memory_for_tests();
    let id = ignored(&store, "hi");
    assert!(unsent(&store, &id));
    let from = &[State::Waiting][..];
    store
        .set_state(&id, from, State::Waiting, Some(Why::Turn), None, 4)
        .unwrap();
    assert!(unsent(&store, &id), "a gate that parks the row keeps it");
    store.take(&id, 5).unwrap().unwrap();
    assert!(unsent(&store, &id), "the retry under way keeps it");
    store
        .set_state(
            &id,
            &[State::Sending],
            State::Unsure,
            Some(Why::NotFound),
            None,
            6,
        )
        .unwrap();
    assert!(!unsent(&store, &id), "Unsure drops it");
    for settled in [State::InQueue, State::Box, State::Stopped, State::Gone] {
        let id = ignored(&store, "again");
        store
            .set_state(&id, &[State::Waiting], settled, None, None, 7)
            .unwrap();
        assert!(!unsent(&store, &id), "{settled:?} drops it");
    }
}

#[test]
fn a_persons_resend_or_edit_drops_the_mark_and_a_try_put_back_keeps_it() {
    let store = OutboxStore::in_memory_for_tests();
    let id = ignored(&store, "hi");
    store.restart(&id, &[State::Waiting], false, 4).unwrap();
    assert!(!unsent(&store, &id));
    let id = ignored(&store, "two");
    store.requeue(&id, &[State::Waiting], false, 4).unwrap();
    assert!(!unsent(&store, &id));
    let id = ignored(&store, "three");
    store.edit(&id, "three, changed", 4).unwrap();
    assert!(!unsent(&store, &id));
    let id = ignored(&store, "four");
    store.take(&id, 5).unwrap().unwrap();
    store.untake(&id, false, 1, 6).unwrap();
    assert!(unsent(&store, &id));
}

#[test]
fn a_settled_row_cannot_be_marked() {
    let store = OutboxStore::in_memory_for_tests();
    let id = store.insert(&new("hi"), 1).unwrap().id;
    store.take(&id, 2).unwrap().unwrap();
    store
        .set_state(
            &id,
            &[State::Sending],
            State::Unsure,
            Some(Why::NotFound),
            None,
            3,
        )
        .unwrap();
    assert!(!store.set_unsent(&id, true).unwrap());
    assert!(!unsent(&store, &id));
}

#[test]
fn a_database_from_before_the_mark_gets_the_column_and_keeps_its_rows() {
    let tmp = TempDir::new("outbox-v10");
    let dir = tmp.path("data");
    let id = OutboxStore::open(&dir)
        .unwrap()
        .insert(&new("kept"), 1)
        .unwrap()
        .id;
    {
        let db = rusqlite::Connection::open(store::db_path(&dir)).unwrap();
        db.execute_batch("ALTER TABLE outbox DROP COLUMN unsent; PRAGMA user_version = 10;")
            .unwrap();
    }
    let outbox = OutboxStore::open(&dir).unwrap();
    let row = outbox.get(&id).unwrap().unwrap();
    assert_eq!((row.text.as_str(), row.unsent), ("kept", false));
    let version: i64 = store::open(&dir)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, crate::store::SCHEMA);
}

#[test]
fn a_message_taken_back_holds_nothing_and_an_older_daemon_still_reads_it() {
    let tmp = TempDir::new("outbox-taken-back");
    let store = OutboxStore::open(tmp.root()).unwrap();
    let id = store.insert(&new("hi"), 1).unwrap().id;
    let behind = store.insert(&new("next"), 2).unwrap().id;
    assert!(!store.take_back(&id, 3).unwrap(), "it isn't on its way");
    store.take(&id, 3).unwrap().unwrap();
    assert!(store.take_back(&id, 4).unwrap());
    let row = store.get(&id).unwrap().unwrap();
    assert_eq!((row.state, row.why), (State::Unsure, Some(Why::TakenBack)));
    assert_eq!((row.aside_ms, row.next_ms), (Some(4), None));
    assert_eq!(store.head("s").unwrap().map(|head| head.id), Some(behind));
    let db = store::open(tmp.root()).unwrap();
    let stored: String = db
        .query_row("SELECT why FROM outbox WHERE id = ?1", [&id], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, "restart", "a word every daemon knows");
    let queued = store.requeue(&id, &[State::Unsure], false, 5);
    assert_eq!(queued, Ok(Change::Done));
    let again = store.get(&id).unwrap().unwrap();
    assert_eq!(
        (again.state, again.why, again.unsent),
        (State::Queued, None, false)
    );
}

#[test]
fn a_message_a_dead_session_never_read_holds_like_an_unsure_one_and_an_older_daemon_reads_it() {
    let tmp = TempDir::new("outbox-lost");
    let store = OutboxStore::open(tmp.root()).unwrap();
    let id = store.insert(&new("hi"), 1).unwrap().id;
    let from = [State::Queued];
    assert!(store
        .set_state(&id, &from, State::Unsure, Some(Why::Lost), None, 4)
        .unwrap());
    let row = store.get(&id).unwrap().unwrap();
    assert_eq!((row.state, row.why), (State::Unsure, Some(Why::Lost)));
    assert_eq!(
        (row.aside_ms, row.aside_at_ms),
        (None, Some(4 + UNSURE_HOLD_MS))
    );
    let db = store::open(tmp.root()).unwrap();
    let stored: String = db
        .query_row("SELECT why FROM outbox WHERE id = ?1", [&id], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, "dropped", "a word every daemon knows");
    let queued = store.requeue(&id, &[State::Unsure], false, 5);
    assert_eq!(queued, Ok(Change::Done));
    let again = store.get(&id).unwrap().unwrap();
    assert_eq!((again.why, again.unsent), (None, false));
}

#[test]
fn a_row_keeps_the_process_that_held_it_for_that_try_only() {
    let tmp = TempDir::new("outbox-held-by");
    let store = OutboxStore::open(tmp.root()).unwrap();
    let id = store.insert(&new("hi"), 1).unwrap().id;
    let own = |start| ProcessId { pid: 100, start };
    let taken = store.take(&id, 2).unwrap().unwrap();
    assert!(!store.set_held_by(&taken, own(None)).unwrap(), "no start");
    assert!(store.set_held_by(&taken, own(Some(7_421))).unwrap());
    let to = |from: State, to: State, now| {
        assert!(store.set_state(&id, &[from], to, None, None, now).unwrap());
    };
    to(State::Sending, State::InQueue, 3);
    let held = || store.get(&id).unwrap().unwrap().held_by;
    assert_eq!(held(), Some(own(Some(7_421))));
    assert!(!store.set_held_by(&taken, own(Some(9))).unwrap(), "settled");
    to(State::InQueue, State::Unsure, 4);
    store.requeue(&id, &[State::Unsure], false, 5).unwrap();
    store.take(&id, 6).unwrap().unwrap();
    assert_eq!(
        held(),
        None,
        "a newer try, by any daemon, has no holder yet"
    );
}
