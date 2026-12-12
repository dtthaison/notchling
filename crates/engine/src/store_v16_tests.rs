use super::migrate;
use rusqlite::Connection;

const NEW_TABLES: [&str; 4] = [
    "bot_run_sessions",
    "work_links",
    "work_reports",
    "work_requests",
];

const NEW_COLUMNS: [(&str, &str); 26] = [
    ("work_items", "organization"),
    ("work_items", "origin"),
    ("work_items", "detail"),
    ("work_items", "since_ms"),
    ("work_items", "rev"),
    ("work_items", "seen"),
    ("work_items", "size"),
    ("work_items", "proposed_by"),
    ("work_items", "issue"),
    ("work_items", "pinned_sha"),
    ("work_items", "closed_ms"),
    ("work_items", "until_ms"),
    ("work_items", "attempt"),
    ("work_items", "held"),
    ("work_items", "spec"),
    ("work_events", "by"),
    ("work_events", "card"),
    ("work_notes", "for_bot"),
    ("work_notes", "used_by"),
    ("work_notes", "used_ms"),
    ("work_notes", "device"),
    ("bot_outputs", "trigger_id"),
    ("bot_outputs", "keep"),
    ("bot_outputs", "masked"),
    ("bot_outputs", "removed_ms"),
    ("bot_outputs", "place"),
];

pub(super) fn shape(db: &Connection) -> (Vec<String>, Vec<String>) {
    let mut tables = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .expect("tables");
    let names: Vec<String> = tables
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    let mut columns = Vec::new();
    for name in names {
        let mut info = db
            .prepare(&format!("PRAGMA table_info({name})"))
            .expect("info");
        let rows: Vec<String> = info
            .query_map([], |r| {
                Ok(format!(
                    "{name}.{} {} {} {:?} {}",
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?
                ))
            })
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("columns");
        columns.extend(rows);
    }
    columns.sort();
    let mut indexes = db
        .prepare(
            "SELECT name || ' ' || sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL",
        )
        .expect("indexes");
    let mut found: Vec<String> = indexes
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("indexes");
    found.sort();
    (columns, found)
}

fn database_at_15() -> Connection {
    let db = Connection::open_in_memory().expect("db");
    migrate(&db).expect("migrate");
    for table in NEW_TABLES {
        db.execute_batch(&format!("DROP TABLE {table}"))
            .expect("drop table");
    }
    db.execute_batch(
        "DROP INDEX work_items_open_key;
         CREATE UNIQUE INDEX work_items_dedupe
             ON work_items(project, dedupe_key) WHERE dedupe_key IS NOT NULL;",
    )
    .expect("old index");
    for (table, column) in NEW_COLUMNS {
        db.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
            .expect("drop column");
    }
    db.execute_batch("PRAGMA user_version = 15")
        .expect("version");
    db
}

#[test]
fn a_database_at_15_migrates_to_the_current_schema() {
    let fresh = Connection::open_in_memory().expect("db");
    migrate(&fresh).expect("fresh");
    let old = database_at_15();
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .expect("version");
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
}

#[test]
fn the_old_dedupe_index_is_gone_and_the_open_key_index_is_there() {
    let old = database_at_15();
    migrate(&old).expect("upgrade");
    let names: Vec<String> = old
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
        .expect("indexes")
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    assert!(!names.iter().any(|n| n == "work_items_dedupe"), "{names:?}");
    assert!(
        names.iter().any(|n| n == "work_items_open_key"),
        "{names:?}"
    );
}

fn add(db: &Connection, id: &str, key: &str, state: &str) -> rusqlite::Result<usize> {
    db.execute(
        "INSERT INTO work_items (id, project, kind, title, state, priority, dedupe_key, links,
             created_ms, updated_ms) VALUES (?1, 'p', 'bug', 't', ?2, 'normal', ?3, '[]', 1, 1)",
        rusqlite::params![id, state, key],
    )
}

#[test]
fn a_closed_item_no_longer_blocks_its_key() {
    let db = Connection::open_in_memory().expect("db");
    migrate(&db).expect("migrate");
    add(&db, "a", "k", "queued").expect("first");
    assert!(add(&db, "b", "k", "queued").is_err());
    db.execute("UPDATE work_items SET state = 'closed' WHERE id = 'a'", [])
        .expect("close");
    add(&db, "b", "k", "queued").expect("second after close");
    db.execute("UPDATE work_items SET state = 'done' WHERE id = 'b'", [])
        .expect("done");
    add(&db, "c", "k", "queued").expect("third after done");
    assert!(add(&db, "d", "k", "queued").is_err());
}

#[test]
fn the_upgrade_backfills_organization_and_since() {
    let old = database_at_15();
    old.execute(
        "INSERT INTO bot_instances (bot, project, organization, level, follow, template_id,
             template_version, template_hash) VALUES ('b', 'p', 'org-1', 'l', 'f', 't', 1, 'h')",
        [],
    )
    .expect("instance");
    add(&old, "a", "k", "queued").expect("item");
    old.execute("UPDATE work_items SET updated_ms = 77", [])
        .expect("touch");
    migrate(&old).expect("upgrade");
    let (since, org): (i64, String) = old
        .query_row(
            "SELECT since_ms, organization FROM work_items WHERE id = 'a'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("row");
    assert_eq!(since, 77);
    assert_eq!(org, "org-1");
}
