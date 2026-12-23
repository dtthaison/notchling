use super::{migrate, store_v16_tests::shape};
use rusqlite::Connection;

fn index_names(db: &Connection) -> Vec<String> {
    let mut statement = db
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'index' AND name NOT LIKE 'sqlite_autoindex_%'",
        )
        .expect("names");
    let mut found: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    found.sort();
    found
}

#[test]
fn a_database_at_18_gets_the_verdict_table_at_19() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP INDEX bot_verdicts_project;
         DROP TABLE bot_verdicts;
         PRAGMA user_version = 18;",
    )
    .expect("version 18 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    assert_eq!(index_names(&old), index_names(&fresh));
    assert!(index_names(&old).contains(&"bot_verdicts_project".to_string()));
    old.execute(
        "INSERT INTO bot_verdicts
             (repo, number, project, class, outcome, detail, missing, issue_hash, created_ms)
         VALUES ('a/b', 1, 'p', 'bug', 'reproduced', 'd', '[]', 'h', 1)",
        [],
    )
    .expect("verdict row");
}
