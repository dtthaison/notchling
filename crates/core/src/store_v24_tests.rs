use crate::store::{migrate, store_v16_tests::shape, SCHEMA};
use rusqlite::Connection;

#[test]
fn a_database_at_23_gets_the_message_grants_at_24() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch("DROP TABLE say_grants; PRAGMA user_version = 23;")
        .expect("version 23 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
}
