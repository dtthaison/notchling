use crate::store::{migrate, store_v16_tests::shape, SCHEMA};
use rusqlite::Connection;

#[test]
fn a_database_at_24_gets_the_head_passes_at_25() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch("DROP TABLE bot_head_passes; PRAGMA user_version = 24;")
        .expect("version 24 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
}
