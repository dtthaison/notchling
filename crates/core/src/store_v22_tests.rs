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
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    old.execute(
        "INSERT INTO bot_skills (organization, bot, name, description, source, origin, sha256,
             size, at_ms, by, enabled)
         VALUES ('personal', 'assistant', 'brief', 'd', 'builtin', '', 's', 1, 2, 'owner', 1)",
        [],
    )
    .expect("skill row");
}

#[test]
fn a_database_at_21_imports_the_skill_rows_kept_in_files() {
    let data = crate::test_tmp::sweep_at_exit(std::env::temp_dir().join(format!(
        "nl-store22-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    )));
    std::fs::create_dir_all(data.join("bot-history/personal/assistant")).expect("history");
    std::fs::write(
        data.join("bot-history/personal/assistant/skills.json"),
        br#"[{"name":"brief","description":"Briefs.","source":"builtin","sha256":"abc","size":3,"at":5,"by":"owner","enabled":false},
            {"name":"../../x","description":"d","source":"own","sha256":"def","size":1,"at":1,"by":"owner","enabled":true}]"#,
    )
    .expect("old rows");
    let db = Connection::open(data.join("notchling.db")).expect("db");
    migrate(&db).expect("initial schema");
    db.execute_batch(
        "DROP TABLE bot_skills;
         INSERT INTO bot_personal (organization, bot, installed_hash, installed_ms, installed_by)
             VALUES ('personal', 'assistant', 'h', 1, 'owner');
         PRAGMA user_version = 21;",
    )
    .expect("version 21 shape");
    migrate(&db).expect("upgrade");
    let row: (String, String, i64, bool) = db
        .query_row(
            "SELECT name, sha256, at_ms, enabled FROM bot_skills WHERE organization = 'personal' AND bot = 'assistant'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("imported row");
    assert_eq!(row, ("brief".into(), "abc".into(), 5, false));
    let n: i64 = db
        .query_row("SELECT COUNT(*) FROM bot_skills", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 1, "a row whose name is not a slug is not imported");
}

#[path = "store_v23_tests.rs"]
mod store_v23_tests;
#[path = "store_v24_tests.rs"]
mod store_v24_tests;
#[path = "store_v25_tests.rs"]
mod store_v25_tests;
#[path = "store_v26_tests.rs"]
mod store_v26_tests;
