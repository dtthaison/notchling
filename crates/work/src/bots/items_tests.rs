use super::*;
use crate::bots::{Ask, Detail, ItemEvent, LeaseError, Resume};

const T0: i64 = 100 * DAY_MS;

fn put(store: &BotStore, id: &str, state: State, parent: Option<&str>, now: i64) {
    let mut item = WorkItem::new(id, "acme/app", "bug", "t", now);
    item.state = state;
    item.parent = parent.map(str::to_string);
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();
}

#[test]
fn a_proposed_item_untouched_for_thirty_days_closes() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-old", State::Proposed, None, T0);
    put(&store, "w-new", State::Proposed, None, T0 + 1);
    let edge = T0 + STALE_DAYS * DAY_MS;
    assert!(store.sweep(edge - 1).unwrap().closed.is_empty());
    let swept = store.sweep(edge + 1).unwrap();
    assert_eq!(swept.closed, vec!["w-old".to_string()]);
    let item = store.get_item("w-old").unwrap().unwrap();
    assert_eq!(item.state, State::Closed);
    assert_eq!(item.detail.as_deref(), Some("stale"));
    assert_eq!(item.closed, Some(edge + 1));
    assert_eq!(
        store.sweep(edge + 2).unwrap().closed,
        vec!["w-new".to_string()]
    );
}

#[test]
fn a_parked_item_returns_once_when_until_passes() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Building, None, T0);
    store
        .apply_by(
            "w-1",
            ItemEvent::Park,
            T0 + 1,
            None,
            &Actor::by("app").until(Some(T0 + 100)),
        )
        .unwrap();
    let item = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(item.detail.as_deref(), Some("by_you"));
    assert_eq!(item.until, Some(T0 + 100));
    assert!(store.sweep(T0 + 99).unwrap().unparked.is_empty());
    assert_eq!(
        store.sweep(T0 + 100).unwrap().unparked,
        vec!["w-1".to_string()]
    );
    assert!(store.sweep(T0 + 101).unwrap().unparked.is_empty());
    let item = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(item.state, State::Building);
    assert_eq!(item.until, None);
    assert_eq!(item.detail, None);
}

#[test]
fn a_parked_item_wakes_into_the_step_it_was_parked_in() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Building, None, T0);
    store
        .apply("w-1", ItemEvent::Step(Detail::StepUp), T0 + 1, None)
        .unwrap();
    store
        .apply_by(
            "w-1",
            ItemEvent::Park,
            T0 + 2,
            None,
            &Actor::by("app").detail("budget").until(Some(T0 + 100)),
        )
        .unwrap();
    let parked = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(parked.detail.as_deref(), Some("budget"));
    store.sweep(T0 + 100).unwrap();
    let item = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(item.state, State::Building);
    assert_eq!(item.detail.as_deref(), Some("step_up"));
    store
        .apply_by(
            "w-1",
            ItemEvent::Park,
            T0 + 200,
            None,
            &Actor::by("app").until(Some(T0 + 300)),
        )
        .unwrap();
    store.sweep(T0 + 300).unwrap();
    let item = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(item.detail.as_deref(), Some("step_up"));
    store
        .apply("w-1", ItemEvent::Step(Detail::Checking), T0 + 301, None)
        .unwrap();
    store
        .apply_by(
            "w-1",
            ItemEvent::Park,
            T0 + 302,
            None,
            &Actor::by("app").until(Some(T0 + 400)),
        )
        .unwrap();
    store.sweep(T0 + 400).unwrap();
    let item = store.get_item("w-1").unwrap().unwrap();
    assert_eq!(item.detail.as_deref(), Some("checking"));
}

#[test]
fn a_park_with_no_until_stays_parked() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Queued, None, T0);
    store.apply("w-1", ItemEvent::Park, T0 + 1, None).unwrap();
    assert!(store.sweep(T0 + 1000 * DAY_MS).unwrap().unparked.is_empty());
    assert_eq!(
        store.get_item("w-1").unwrap().unwrap().state,
        State::Parked(Resume::Queued)
    );
}

#[test]
fn a_split_is_done_when_every_child_is() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-p", State::Split, None, T0);
    put(&store, "w-a", State::Done, Some("w-p"), T0);
    put(&store, "w-b", State::Building, Some("w-p"), T0);
    assert!(store.sweep(T0 + 5).unwrap().finished.is_empty());
    store.apply("w-b", ItemEvent::Closed, T0 + 6, None).unwrap();
    assert!(store.sweep(T0 + 7).unwrap().finished.is_empty());
    put(&store, "w-q", State::Split, None, T0);
    assert!(store.sweep(T0 + 8).unwrap().finished.is_empty());
}

#[test]
fn a_terminal_item_never_changes() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Done, None, T0);
    for event in [
        ItemEvent::Closed,
        ItemEvent::Park,
        ItemEvent::Stop,
        ItemEvent::QueuedLabel,
    ] {
        assert!(store.apply("w-1", event, T0 + 1, None).is_err());
    }
    assert_eq!(store.get_item("w-1").unwrap().unwrap().rev, 0);
}

#[test]
fn held_is_set_cleared_and_logged_once() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Building, None, T0);
    assert!(store.set_held("w-1", true, "app", None, T0 + 1).unwrap());
    assert!(!store.set_held("w-1", true, "app", None, T0 + 2).unwrap());
    assert!(store.get_item("w-1").unwrap().unwrap().held);
    assert!(store
        .set_held("w-1", false, "app", Some("c1"), T0 + 3)
        .unwrap());
    let kinds: Vec<_> = store
        .events("w-1")
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.card))
        .collect();
    assert!(kinds.contains(&(EventKind::Held, None)));
    assert!(kinds.contains(&(EventKind::Released, Some("c1".to_string()))));
    assert!(matches!(
        store.set_held("w-none", true, "app", None, T0),
        Err(StoreError::Missing)
    ));
}

#[test]
fn the_page_filters_cuts_and_continues() {
    let store = BotStore::in_memory_for_tests();
    for n in 0..5 {
        put(&store, &format!("w-{n}"), State::Building, None, T0 + n);
    }
    put(&store, "w-q", State::Queued, None, T0 + 9);
    put(&store, "w-s", State::Split, None, T0 + 10);
    let mut query = ItemQuery {
        project: Some("acme/app".to_string()),
        shown: vec!["building".to_string()],
        limit: 4,
        ..ItemQuery::default()
    };
    let (first, next) = store.page_items(&query).unwrap();
    assert_eq!(first.len(), 4);
    assert_eq!(first[0].id, "w-s");
    let cursor = parse_cursor(&next.unwrap()).unwrap();
    query.before = Some(cursor);
    let (rest, next) = store.page_items(&query).unwrap();
    assert_eq!(rest.len(), 2);
    assert!(next.is_none());
    query.before = None;
    query.shown = vec!["queued".to_string()];
    assert_eq!(store.page_items(&query).unwrap().0.len(), 1);
    query.shown.clear();
    query.organization = Some("elsewhere".to_string());
    assert!(store.page_items(&query).unwrap().0.is_empty());
}

#[test]
fn steering_notes_cap_at_five_open_and_are_used_once() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Planning, None, T0);
    for n in 0..5 {
        assert!(store
            .add_steer(
                "w-1",
                "app",
                Some("mac"),
                None,
                &format!("note {n}"),
                T0 + n
            )
            .unwrap()
            .is_some());
    }
    assert!(store
        .add_steer("w-1", "app", None, None, "six", T0 + 9)
        .unwrap()
        .is_none());
    let used = store.use_steers("w-1", "planner", T0 + 20).unwrap();
    assert_eq!(used.len(), 5);
    assert!(store
        .use_steers("w-1", "planner", T0 + 21)
        .unwrap()
        .is_empty());
    assert!(store
        .add_steer("w-1", "app", None, Some("builder"), "for builder", T0 + 30)
        .unwrap()
        .is_some());
    assert!(store
        .use_steers("w-1", "planner", T0 + 31)
        .unwrap()
        .is_empty());
    assert_eq!(
        store.use_steers("w-1", "builder", T0 + 32).unwrap().len(),
        1
    );
}

#[test]
fn the_plan_edit_and_split_paths_set_details() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::WaitingForYou(Ask::Plan), None, T0);
    store
        .apply("w-1", ItemEvent::SplitApproved, T0 + 1, None)
        .unwrap();
    assert_eq!(store.get_item("w-1").unwrap().unwrap().state, State::Split);
    put(&store, "w-2", State::WaitingForYou(Ask::Plan), None, T0);
    store
        .apply("w-2", ItemEvent::PlanApproved, T0 + 1, None)
        .unwrap();
    let item = store.get_item("w-2").unwrap().unwrap();
    assert_eq!(item.state, State::Building);
    assert_eq!(item.detail.as_deref(), Some("no_builder"));
    put(&store, "w-3", State::Queued, None, T0);
    store
        .apply("w-3", ItemEvent::Refused, T0 + 1, None)
        .unwrap();
    let item = store.get_item("w-3").unwrap().unwrap();
    assert_eq!(item.state, State::Blocked(Resume::Queued));
    assert_eq!(item.detail.as_deref(), Some("refused"));
}

#[test]
fn a_held_item_is_not_picked_up_and_a_release_lets_it_go() {
    let store = BotStore::in_memory_for_tests();
    put(&store, "w-1", State::Building, None, T0);
    store.set_held("w-1", true, "app", None, T0 + 1).unwrap();
    assert!(matches!(
        store.acquire("w-1", "r1", T0 + 2, 1000),
        Err(LeaseError::Lost)
    ));
    store.set_held("w-1", false, "app", None, T0 + 3).unwrap();
    assert!(store.acquire("w-1", "r1", T0 + 4, 1000).is_ok());
}
