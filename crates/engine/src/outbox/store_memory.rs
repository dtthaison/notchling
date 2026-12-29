use super::{db_err, OutboxStore};
use crate::store;
use rusqlite::backup::Backup;
use rusqlite::Connection;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

static EMPTY: OnceLock<Mutex<Connection>> = OnceLock::new();

fn empty() -> Result<&'static Mutex<Connection>, String> {
    if let Some(made) = EMPTY.get() {
        return Ok(made);
    }
    let db = store::open_in_memory()?;
    Ok(EMPTY.get_or_init(|| Mutex::new(db)))
}

impl OutboxStore {
    pub fn in_memory() -> Result<OutboxStore, String> {
        let mut db = Connection::open_in_memory().map_err(db_err)?;
        let empty = empty()?.lock().unwrap_or_else(|e| e.into_inner());
        let copy = Backup::new(&empty, &mut db).map_err(db_err)?;
        copy.step(-1).map_err(db_err)?;
        drop(copy);
        Ok(OutboxStore {
            db: Mutex::new(db),
            failed_stops: Mutex::new(HashSet::new()),
        })
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn in_memory_for_tests() -> OutboxStore {
        OutboxStore::in_memory().expect("in-memory outbox")
    }
}
