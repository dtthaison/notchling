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
         DROP TABLE bot_personal;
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
    assert_eq!(version, super::SCHEMA);
    assert_eq!(shape(&old), shape(&fresh));
    let columns: Vec<String> = old
        .prepare("SELECT name FROM pragma_table_info('bot_instances')")
        .expect("columns")
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("names");
    assert!(!columns.iter().any(|c| c == "kind"));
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
    assert_eq!(store.set_paused(None, false).expect("resume all"), 1);
    assert!(
        store
            .load_personal("personal", "assistant")
            .expect("load")
            .expect("kept")
            .paused
    );
}

#[test]
fn a_personal_bot_is_out_of_reach_of_project_paths_named_like_it() {
    let store = BotStore::in_memory_for_tests();
    store
        .save_personal("personal", "assistant", &state())
        .expect("save");
    for project in ["personal", "personal:personal"] {
        store
            .upsert_instance(&Instance {
                bot: "assistant".into(),
                project: project.into(),
                organization: "personal".into(),
                level: Level::Active,
                follow: Follow::Pin,
                template: TemplateRef {
                    id: "assistant".into(),
                    version: 1,
                    hash: "t".into(),
                },
            })
            .expect("project bot");
        store.set_paused(Some(project), true).expect("pause");
    }
    let st = store
        .load_personal("personal", "assistant")
        .expect("load")
        .expect("kept");
    assert_eq!(st, state());
    store
        .save_personal("personal", "assistant", &state())
        .expect("save again");
    assert_eq!(store.list_instances(None, None).expect("projects").len(), 2);
    assert!(store
        .list_instances(None, None)
        .expect("projects")
        .iter()
        .all(|i| i.template.hash == "t"));
    store
        .remove_personal("personal", "assistant")
        .expect("remove");
    assert_eq!(
        store.load_personal("personal", "assistant").expect("gone"),
        None
    );
    assert_eq!(store.list_instances(None, None).expect("kept").len(), 2);
}
