use super::OutboxStore;
use crate::store;
use rusqlite::backup::Backup;
use rusqlite::Connection;
use std::sync::{Mutex, OnceLock};

static EMPTY: OnceLock<Mutex<Connection>> = OnceLock::new();

fn migrated() -> Mutex<Connection> {
    let db = Connection::open_in_memory().expect("in-memory database");
    store::migrate(&db).expect("migrate");
    Mutex::new(db)
}

impl OutboxStore {
    pub fn in_memory_for_tests() -> OutboxStore {
        let mut db = Connection::open_in_memory().expect("in-memory database");
        let empty = EMPTY.get_or_init(migrated);
        let empty = empty.lock().unwrap_or_else(|e| e.into_inner());
        let copy = Backup::new(&empty, &mut db).expect("a copy");
        copy.step(-1).expect("copied");
        drop(copy);
        OutboxStore { db: Mutex::new(db) }
    }
}
