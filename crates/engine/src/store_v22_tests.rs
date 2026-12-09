use super::{migrate, store_v16_tests::shape};
use rusqlite::Connection;

#[test]
fn a_database_at_21_gets_the_skill_table_at_22() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP TABLE bot_skills;
         PRAGMA user_version = 21;",
    )
    .expect("version 21 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, 22);
    assert_eq!(shape(&old), shape(&fresh));
    old.execute(
        "INSERT INTO bot_skills (organization, bot, name, description, source, origin, sha256,
             size, at_ms, by, enabled)
         VALUES ('personal', 'assistant', 'brief', 'd', 'builtin', '', 's', 1, 2, 'owner', 1)",
        [],
    )
    .expect("skill row");
}
