use super::*;
use crate::bots::machine::State;
use crate::bots::model::WorkItem;
use crate::bots::templates;

fn item(id: &str, project: &str, key: &str) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        project: project.to_string(),
        parent: None,
        kind: "fix".to_string(),
        title: "t".to_string(),
        state: State::Proposed,
        owner: None,
        priority: "normal".to_string(),
        dedupe_key: Some(key.to_string()),
        links: Vec::new(),
        created: 1,
        updated: 1,
        ..WorkItem::new("", "", "", "", 0)
    }
}

fn store_with_item() -> BotStore {
    let store = BotStore::in_memory_for_tests();
    store.insert_item(&item("w-1", "p", "k")).unwrap();
    store
}

#[test]
fn a_note_is_stored_and_logged_without_its_text() {
    let store = store_with_item();
    let n = store
        .add_note("w-1", "note", "bot:scout", "secret words", 10)
        .unwrap();
    let notes = store.notes("w-1", None).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].n, notes[0].text.as_str()), (n, "secret words"));
    let events = store.recent_events("w-1", 50).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, EventKind::Noted);
    assert_eq!(events[1].count, Some(n));
    assert!(!format!("{events:?}").contains("secret words"));
}

#[test]
fn notes_of_each_kind_log_their_own_event_and_filter_by_kind() {
    let store = store_with_item();
    store.add_note("w-1", "report", "r", "pass", 1).unwrap();
    store.add_note("w-1", "steer", "app", "left", 2).unwrap();
    store.add_note("w-1", "why", "r", "because", 3).unwrap();
    assert_eq!(store.notes("w-1", Some("steer")).unwrap().len(), 1);
    assert_eq!(store.notes("w-1", None).unwrap().len(), 3);
    let kinds: Vec<EventKind> = store
        .recent_events("w-1", 50)
        .unwrap()
        .iter()
        .map(|e| e.kind)
        .collect();
    assert!(kinds.contains(&EventKind::Reported));
    assert!(kinds.contains(&EventKind::Steered));
    assert!(kinds.contains(&EventKind::Noted));
}

#[test]
fn a_note_for_a_missing_item_is_refused() {
    let store = BotStore::in_memory_for_tests();
    assert!(matches!(
        store.add_note("w-none", "note", "x", "y", 1),
        Err(StoreError::Missing)
    ));
}

#[test]
fn the_quota_counts_per_who_kind_and_day() {
    let store = BotStore::in_memory_for_tests();
    for _ in 0..3 {
        assert!(store.take_quota("a", "k", 3, 1_000).unwrap());
    }
    assert!(!store.take_quota("a", "k", 3, 1_000).unwrap());
    assert!(store.take_quota("b", "k", 3, 1_000).unwrap());
    assert!(store.take_quota("a", "other", 3, 1_000).unwrap());
    assert!(store.take_quota("a", "k", 3, 1_000 + DAY_MS).unwrap());
}

#[test]
fn a_given_back_quota_frees_one_use_of_that_day_only() {
    let store = BotStore::in_memory_for_tests();
    assert!(store.take_quota("a", "k", 1, 1_000).unwrap());
    assert!(!store.take_quota("a", "k", 1, 1_000).unwrap());
    assert!(!store.give_quota("a", "k", 1_000 + DAY_MS).unwrap());
    assert!(store.give_quota("a", "k", 1_000).unwrap());
    assert_eq!(store.quota_used("a", "k", 1_000).unwrap(), 0);
    assert!(!store.give_quota("a", "k", 1_000).unwrap());
    assert!(store.take_quota("a", "k", 1, 1_000).unwrap());
}

#[test]
fn pausing_one_bot_leaves_the_others_of_its_project() {
    let store = BotStore::in_memory_for_tests();
    let template = templates::find("maintainer").unwrap();
    for (instance, _) in template.instances("a", "personal", &[]) {
        store.upsert_instance(&instance).unwrap();
    }
    assert!(store.set_bot_paused("builder", "a").unwrap());
    assert!(!store.set_bot_paused("builder", "a").unwrap());
    assert!(!store.set_bot_paused("ghost", "a").unwrap());
    assert!(store.paused("builder", "a").unwrap());
    assert_eq!(store.set_paused(Some("a"), true).unwrap(), 5);
}

fn with_instances(store: &BotStore, projects: &[&str]) {
    let template = templates::find("maintainer").unwrap();
    for project in projects {
        for (instance, _) in template.instances(project, "personal", &[]) {
            store.upsert_instance(&instance).unwrap();
        }
    }
}

#[test]
fn resuming_a_project_clears_its_failed_post_count_only() {
    let store = BotStore::in_memory_for_tests();
    with_instances(&store, &["a", "b"]);
    for project in ["a", "b"] {
        store.count_post_failure(project).unwrap();
        store.count_post_failure(project).unwrap();
    }
    store.set_paused(Some("a"), true).unwrap();
    assert_eq!(store.count_post_failure("a").unwrap(), 3);
    store.set_paused(Some("a"), false).unwrap();
    assert_eq!(store.count_post_failure("a").unwrap(), 1);
    assert_eq!(store.count_post_failure("b").unwrap(), 3);
    store.set_paused(Some("b"), true).unwrap();
    store.set_paused(None, false).unwrap();
    assert_eq!(store.count_post_failure("b").unwrap(), 1);
}

#[test]
fn an_unpause_of_a_running_project_keeps_its_failed_post_count() {
    let store = BotStore::in_memory_for_tests();
    with_instances(&store, &["a", "b"]);
    for project in ["a", "b"] {
        store.count_post_failure(project).unwrap();
        store.count_post_failure(project).unwrap();
    }
    store.set_paused(Some("a"), false).unwrap();
    assert_eq!(store.count_post_failure("a").unwrap(), 3);
    store.set_paused(Some("b"), true).unwrap();
    store.set_paused(None, false).unwrap();
    assert_eq!(store.count_post_failure("a").unwrap(), 4);
    assert_eq!(store.count_post_failure("b").unwrap(), 1);
}

#[test]
fn priority_is_set_and_logged() {
    let store = store_with_item();
    store.set_priority("w-1", "high", 5).unwrap();
    assert_eq!(store.get_item("w-1").unwrap().unwrap().priority, "high");
    let events = store.recent_events("w-1", 50).unwrap();
    assert!(events.iter().any(|e| e.kind == EventKind::PriorityChanged));
    assert!(matches!(
        store.set_priority("w-none", "low", 5),
        Err(StoreError::Missing)
    ));
}

#[test]
fn a_project_priority_defaults_to_normal_and_is_kept() {
    let store = BotStore::in_memory_for_tests();
    assert_eq!(store.project_priority("p").unwrap(), "normal");
    store.set_project_priority("p", "low").unwrap();
    assert_eq!(store.project_priority("p").unwrap(), "low");
    assert_eq!(store.project_priority("q").unwrap(), "normal");
}

#[test]
fn a_project_priority_leaves_the_settings_table_alone() {
    let store = BotStore::in_memory_for_tests();
    store.set_project_priority("p", "high").unwrap();
    let rows: i64 = store
        .lock()
        .query_row("SELECT COUNT(*) FROM settings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn agent_notes_are_counted_apart_from_the_apps() {
    let store = store_with_item();
    store.add_note("w-1", "note", "bot:scout", "a", 1).unwrap();
    store.add_note("w-1", "note", "session:s1", "b", 2).unwrap();
    store.add_note("w-1", "note", "app", "c", 3).unwrap();
    store.add_note("w-1", "steer", "app", "d", 4).unwrap();
    store
        .add_note("w-1", "report", "bot:scout", "e", 5)
        .unwrap();
    assert_eq!(store.agent_note_count("w-1").unwrap(), 2);
    assert_eq!(store.agent_note_count("w-none").unwrap(), 0);
}

#[test]
fn the_item_key_finds_the_item_of_one_project_only() {
    let store = store_with_item();
    assert_eq!(store.item_by_key("p", "k").unwrap().as_deref(), Some("w-1"));
    assert_eq!(store.item_by_key("q", "k").unwrap(), None);
    assert_eq!(store.item_by_key("p", "other").unwrap(), None);
}

#[test]
fn pause_and_level_touch_only_the_named_project_and_bot() {
    let store = BotStore::in_memory_for_tests();
    let template = templates::find("maintainer").unwrap();
    for project in ["a", "b"] {
        for (instance, _) in template.instances(project, "personal", &[]) {
            store.upsert_instance(&instance).unwrap();
        }
    }
    assert_eq!(store.set_paused(Some("a"), true).unwrap(), 5);
    assert!(store.paused("builder", "a").unwrap());
    assert!(!store.paused("builder", "b").unwrap());
    assert_eq!(store.set_paused(None, true).unwrap(), 10);
    assert_eq!(
        store.set_level(Some("builder"), "a", Level::Watch).unwrap(),
        1
    );
    assert_eq!(store.set_level(None, "b", Level::Off).unwrap(), 5);
    assert_eq!(store.set_level(Some("ghost"), "a", Level::Off).unwrap(), 0);
}

#[test]
fn the_templates_are_the_two_the_plan_names() {
    let maintainer = templates::find("maintainer").unwrap();
    assert_eq!(
        maintainer.bot_names(),
        vec!["planner", "builder", "reviewer", "scout", "verifier"]
    );
    let review = templates::find("review-only").unwrap();
    assert_eq!(review.bot_names(), vec!["reviewer"]);
    assert_eq!(review.level, Level::ReviewOnly);
    assert!(templates::find("other").is_none());
}

#[test]
fn a_template_only_list_picks_those_bots_and_every_grant_starts_unfilled() {
    let template = templates::find("maintainer").unwrap();
    let only = vec!["scout".to_string()];
    let pairs = template.instances("p", "personal", &only);
    assert_eq!(pairs.len(), 1);
    let (instance, grant) = &pairs[0];
    assert_eq!(instance.bot, "scout");
    assert_eq!(instance.template.hash, templates::hash_of(template));
    assert_eq!((grant.card_id.as_str(), grant.expires_at), ("", 0));
    assert_eq!(grant.paths, vec!["p".to_string()]);
}

#[test]
fn a_bot_with_an_unknown_level_reads_as_off_and_the_others_are_still_listed() {
    let store = BotStore::in_memory_for_tests();
    with_instances(&store, &["a", "b"]);
    let all = store.list_instances(None, None).unwrap().len();
    assert!(store.unknown_levels().unwrap().is_empty());
    for (bot, level) in [("builder", ""), ("planner", "turbo")] {
        store
            .lock()
            .execute(
                "UPDATE bot_instances SET level = ?2 WHERE bot = ?1 AND project = 'a'",
                params![bot, level],
            )
            .unwrap();
    }
    let listed = store.list_instances(None, None).unwrap();
    assert_eq!(listed.len(), all);
    for i in &listed {
        let broken = i.project == "a" && ["builder", "planner"].contains(&i.bot.as_str());
        assert_eq!(i.level == Level::Off, broken, "{} {}", i.bot, i.project);
    }
    let named = |bot: &str| (bot.to_string(), "a".to_string());
    assert_eq!(
        store.unknown_levels().unwrap(),
        [named("builder"), named("planner")]
    );
    store.set_level(Some("builder"), "a", Level::Watch).unwrap();
    assert_eq!(store.unknown_levels().unwrap(), [named("planner")]);
}
