use super::{migrate, store_v16_tests::shape};
use rusqlite::Connection;

const INDEXES: &[&str] = &[
    "asks_session",
    "asks_state",
    "bot_checks_item",
    "bot_instances_level",
    "bot_issues_project",
    "bot_outputs_run",
    "bot_outputs_sha",
    "bot_publishes_item",
    "bot_run_sessions_session",
    "bot_runs_trigger",
    "bot_triggers_bot",
    "bot_verdicts_project",
    "checks_runs_project",
    "consents_retry",
    "consents_session",
    "consents_state",
    "outbox_age",
    "outbox_session",
    "work_events_item",
    "work_items_open_key",
    "work_items_state",
    "work_notes_item",
    "work_reports_item",
];

const TABLES: &[&str] = &[
    "asks",
    "bot_checks",
    "bot_grants",
    "bot_head_passes",
    "bot_instances",
    "bot_issue_policy",
    "bot_issues",
    "bot_marks",
    "bot_outputs",
    "bot_personal",
    "bot_poll",
    "bot_priority",
    "bot_projects",
    "bot_publishes",
    "bot_quota",
    "bot_review_feedback",
    "bot_reviews",
    "bot_run_sessions",
    "bot_runs",
    "bot_skills",
    "bot_souls",
    "bot_triggers",
    "bot_verdicts",
    "checks_runs",
    "checks_windows",
    "consents",
    "docs",
    "drafts",
    "inbox",
    "meta",
    "outbox",
    "say_grants",
    "settings",
    "work_events",
    "work_items",
    "work_leases",
    "work_links",
    "work_notes",
    "work_reports",
    "work_requests",
    "work_tasks",
];

fn names(db: &Connection, kind: &str, skip: &str) -> Vec<String> {
    let mut statement = db
        .prepare(&format!(
            "SELECT name FROM sqlite_master WHERE type = '{kind}' AND name NOT LIKE '{skip}'"
        ))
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
fn a_database_at_17_gets_the_issue_tables_at_18() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP INDEX bot_issues_project;
         DROP TABLE bot_issues;
         DROP TABLE bot_issue_policy;
         PRAGMA user_version = 17;",
    )
    .expect("version 17 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    assert_eq!(
        names(&old, "index", "sqlite_autoindex_%"),
        names(&fresh, "index", "sqlite_autoindex_%")
    );
    old.execute(
        "INSERT INTO bot_issue_policy (project, policy) VALUES ('p', 'x')",
        [],
    )
    .expect("policy row");
}

#[test]
fn every_table_and_index_is_pinned_to_a_schema_number() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");
    let tables: Vec<String> = TABLES.iter().map(|name| name.to_string()).collect();
    assert_eq!(
        names(&fresh, "table", "sqlite_%"),
        tables,
        "a new table needs a new SCHEMA number and a store_vN_tests.rs"
    );
    let indexes: Vec<String> = INDEXES.iter().map(|name| name.to_string()).collect();
    assert_eq!(
        names(&fresh, "index", "sqlite_autoindex_%"),
        indexes,
        "a new index needs a new SCHEMA number and a store_vN_tests.rs"
    );
}
