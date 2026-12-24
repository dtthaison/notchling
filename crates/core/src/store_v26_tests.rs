use crate::store::{migrate, store_v16_tests::shape, SCHEMA};
use rusqlite::Connection;

#[test]
fn a_database_at_25_gets_the_model_of_a_review_at_26_and_old_rows_name_none() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "ALTER TABLE bot_reviews DROP COLUMN model;
         INSERT INTO bot_reviews (project, repo, pull, head_sha, run, output, verdict,
             total, high, medium, low, too_large, created_ms)
         VALUES ('p', 'o/r', 1, 'a', 'r', 'o', 'merge', 0, 0, 0, 0, 0, 1);
         PRAGMA user_version = 25;",
    )
    .expect("version 25 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    let model: Option<String> = old
        .query_row("SELECT model FROM bot_reviews", [], |row| row.get(0))
        .expect("the old row");
    assert_eq!(model, None);
}
