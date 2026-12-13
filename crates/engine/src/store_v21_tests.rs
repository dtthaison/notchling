use super::{migrate, store_v16_tests::shape};
use crate::bots::store::BotStore;
use rusqlite::Connection;

#[test]
fn a_round_three_database_at_20_is_repaired_at_21() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP TABLE bot_souls;
         DROP TABLE bot_personal;
         CREATE TABLE bot_souls (
             bot TEXT NOT NULL, project TEXT NOT NULL, n INTEGER NOT NULL,
             sha256 TEXT NOT NULL, by TEXT NOT NULL, at_ms INTEGER NOT NULL,
             text TEXT NOT NULL, avatar TEXT,
             PRIMARY KEY (bot, project, n));
         ALTER TABLE bot_instances ADD COLUMN kind TEXT NOT NULL DEFAULT 'project';
         ALTER TABLE bot_instances ADD COLUMN installed_hash TEXT;
         ALTER TABLE bot_instances ADD COLUMN installed_ms INTEGER;
         ALTER TABLE bot_instances ADD COLUMN installed_by TEXT;
         INSERT INTO bot_instances
             (bot, project, organization, level, follow, template_id, template_version,
              template_hash, paused)
         VALUES ('writer', 'p', 'personal', 'active', 'pin', 't', 1, 'h', 0);
         INSERT INTO bot_instances
             (bot, project, organization, level, follow, template_id, template_version,
              template_hash, kind, paused, installed_hash, installed_ms, installed_by)
         VALUES ('assistant', 'personal:personal', 'personal', 'active', 'pin', 'personal',
                 0, 'h1', 'personal', 1, 'h1', 5, 'owner');
         INSERT INTO bot_souls (bot, project, n, sha256, by, at_ms, text, avatar)
         VALUES ('assistant', 'personal:personal', 1, 's1', 'owner', 5, 'soul', NULL);
         PRAGMA user_version = 20;",
    )
    .expect("round three shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    let store = BotStore::from_connection_for_tests(old);
    let st = store
        .load_personal("personal", "assistant")
        .expect("load")
        .expect("moved");
    assert!(st.paused);
    assert_eq!(st.installed_hash, "h1");
    assert_eq!(st.soul.len(), 1);
    assert_eq!(st.soul[0].text, "soul");
    let projects = store.list_instances(None, None).expect("projects");
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].bot, "writer");
}
