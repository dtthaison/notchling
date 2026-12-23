use crate::store::{migrate, store_v16_tests::shape, SCHEMA};
use rusqlite::Connection;

#[test]
fn a_database_at_22_gets_the_nightly_tables_at_23() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP INDEX checks_runs_project;
         DROP TABLE checks_runs;
         DROP TABLE checks_windows;
         PRAGMA user_version = 22;",
    )
    .expect("version 22 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    old.execute(
        "INSERT INTO checks_windows (project, organization, start, end) VALUES ('/p', 'personal', 60, 360)",
        [],
    )
    .expect("window row");
}
