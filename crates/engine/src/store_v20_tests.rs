use super::{migrate, store_v16_tests::shape};
use crate::bots::model::{Follow, Instance, Level, TemplateRef};
use crate::bots::personal::state::{BotState, SoulVersion};
use crate::bots::store::BotStore;
use rusqlite::Connection;

#[test]
fn a_database_at_19_gets_personal_bot_state_at_20() {
    let fresh = Connection::open_in_memory().expect("fresh db");
    migrate(&fresh).expect("fresh migration");

    let old = Connection::open_in_memory().expect("old db");
    migrate(&old).expect("initial schema");
    old.execute_batch(
        "DROP TABLE bot_souls;
         ALTER TABLE bot_instances DROP COLUMN kind;
         ALTER TABLE bot_instances DROP COLUMN installed_hash;
         ALTER TABLE bot_instances DROP COLUMN installed_ms;
         ALTER TABLE bot_instances DROP COLUMN installed_by;
         INSERT INTO bot_instances
             (bot, project, organization, level, follow, template_id, template_version, template_hash)
         VALUES ('writer', 'p', 'personal', 'active', 'pin', 't', 1, 'h');
         PRAGMA user_version = 19;",
    )
    .expect("version 19 shape");
    migrate(&old).expect("upgrade");
    let version: i64 = old
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, 20);
    assert_eq!(shape(&old), shape(&fresh));
    let kind: String = old
        .query_row(
            "SELECT kind FROM bot_instances WHERE bot = 'writer'",
            [],
            |r| r.get(0),
        )
        .expect("kind");
    assert_eq!(kind, "project");
}

fn state() -> BotState {
    let mut st = BotState {
        installed_hash: "h1".into(),
        installed_at: 5,
        installed_by: "owner".into(),
        paused: false,
        soul: Vec::new(),
    };
    for text in ["one", "two"] {
        st.push_soul(SoulVersion {
            n: 0,
            sha256: format!("sha-{text}"),
            by: "owner".into(),
            at: 6,
            text: text.into(),
            avatar: None,
        });
    }
    st
}

#[test]
fn personal_bots_round_trip_and_stay_out_of_project_listings() {
    let store = BotStore::in_memory_for_tests();
    store
        .upsert_instance(&Instance {
            bot: "writer".into(),
            project: "notchling".into(),
            organization: "personal".into(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "writer".into(),
                version: 1,
                hash: "t".into(),
            },
        })
        .expect("project bot");
    assert_eq!(
        store.load_personal("personal", "assistant").expect("none"),
        None
    );
    let mut st = state();
    store
        .save_personal("personal", "assistant", &st)
        .expect("save");
    assert_eq!(
        store.load_personal("personal", "assistant").expect("load"),
        Some(st.clone())
    );
    st.paused = true;
    st.soul.remove(0);
    store
        .save_personal("personal", "assistant", &st)
        .expect("save again");
    assert_eq!(
        store.load_personal("personal", "assistant").expect("load"),
        Some(st)
    );
    assert_eq!(
        store.list_personal().expect("personal"),
        vec![("personal".to_string(), "assistant".to_string())]
    );
    let projects = store.list_instances(None, None).expect("projects");
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].bot, "writer");
    assert!(store
        .list_instances(Some("personal:personal"), None)
        .expect("by project")
        .is_empty());
    assert!(store
        .list_instances(None, Some(Level::Active))
        .expect("by level")
        .iter()
        .all(|i| i.bot == "writer"));
    assert_eq!(store.set_paused(None, false).expect("resume all"), 1);
    assert!(
        store
            .load_personal("personal", "assistant")
            .expect("load")
            .expect("kept")
            .paused
    );
}
