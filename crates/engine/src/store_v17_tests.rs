use super::{migrate, store_v16_tests::shape};
use rusqlite::Connection;

const NEW_TABLES: &[&str] = &["bot_publishes", "bot_checks", "bot_marks"];
const NEW_COLUMNS: &[(&str, &str)] = &[
    ("work_items", "branch"),
    ("work_items", "worktree"),
    ("work_items", "base_sha"),
    ("work_items", "head_sha"),
    ("work_items", "pr"),
    ("work_items", "writer_runs"),
    ("work_items", "step_ups"),
    ("work_items", "fix_rounds"),
    ("work_items", "review_rounds"),
    ("work_items", "ci_rounds"),
    ("work_items", "check_ms"),
    ("work_items", "units"),
    ("work_items", "week_share"),
    ("work_items", "park_step"),
    ("work_items", "notice_ms"),
    ("bot_grants", "powers"),
    ("bot_grants", "renewed_ms"),
    ("bot_runs", "step"),
    ("bot_runs", "delegate"),
    ("bot_runs", "units"),
    ("bot_outputs", "duration_ms"),
    ("bot_outputs", "width"),
    ("bot_outputs", "height"),
    ("bot_outputs", "preview"),
    ("bot_outputs", "generated"),
    ("bot_outputs", "check_id"),
    ("bot_instances", "plan_shortcut"),
];

#[test]
fn a_database_at_16_migrates_to_a_fresh_17() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    for table in NEW_TABLES {
        old.execute_batch(&format!("DROP TABLE {table}"))
            .expect("drop table");
    }
    for (table, column) in NEW_COLUMNS {
        old.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {column}"))
            .expect("drop column");
    }
    old.execute_batch(
        "PRAGMA user_version = 16;
         INSERT INTO work_items (id, project, kind, title, state, priority, links,
             created_ms, updated_ms) VALUES ('old', 'p', 'bug', 'title', 'building', 'normal', '[]', 1, 1);",
    )
    .expect("version 16 data");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    let saved = old
        .query_row(
            "SELECT title, writer_runs, units, notice_ms FROM work_items WHERE id = 'old'",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, f64>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .expect("migrated item");
    assert_eq!(saved, ("title".to_string(), 0, 0.0, None));
}
