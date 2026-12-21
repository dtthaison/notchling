use super::*;
use crate::bots::{Actor, ItemEvent};

const T0: i64 = 100 * DAY_MS;

fn base<'a>(subject: &'a str, now: i64) -> Proposal<'a> {
    Proposal {
        project: "acme/app",
        organization: "personal",
        kind: "bug",
        title: "A title",
        why: None,
        paths: &[],
        links: &[],
        subject: Some(("issue", subject)),
        parent: None,
        by: "session:s1",
        origin: "agent",
        run: None,
        bot: None,
        session: None,
        unverified: false,
        now,
    }
}

fn created(r: Proposed) -> String {
    match r {
        Proposed::Created { id, .. } => id,
        other => panic!("not created: {other:?}"),
    }
}

#[test]
fn one_key_twice_makes_one_item_and_raises_seen() {
    let store = BotStore::in_memory_for_tests();
    let first = [("issue".to_string(), "#1".to_string())];
    let second = [("pr".to_string(), "#2".to_string())];
    let mut p = base("7", T0);
    p.links = &first;
    let id = created(store.propose(&p).unwrap());
    let mut again = base("7", T0 + 5);
    again.links = &second;
    match store.propose(&again).unwrap() {
        Proposed::Duplicate { id: same, seen, .. } => {
            assert_eq!(same, id);
            assert_eq!(seen, 2);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(store.links(&id).unwrap().len(), 2);
    let item = store.get_item(&id).unwrap().unwrap();
    assert_eq!((item.seen, item.rev), (2, 1));
    assert_eq!(store.list_items(Some("acme/app"), None).unwrap().len(), 1);
}

#[test]
fn the_key_comes_from_the_title_and_paths_without_a_subject() {
    let store = BotStore::in_memory_for_tests();
    let paths = ["b.rs".to_string(), "a.rs".to_string()];
    let mut p = base("x", T0);
    p.subject = None;
    p.title = "Fix  the THING";
    p.paths = &paths;
    let id = created(store.propose(&p).unwrap());
    let swapped = ["a.rs".to_string(), "b.rs".to_string()];
    let mut q = base("x", T0 + 1);
    q.subject = None;
    q.title = "fix the thing.";
    q.paths = &swapped;
    assert!(matches!(
        store.propose(&q).unwrap(),
        Proposed::Duplicate { id: same, .. } if same == id
    ));
}

#[test]
fn three_a_run_at_the_edge() {
    let store = BotStore::in_memory_for_tests();
    for n in 0..3 {
        let name = n.to_string();
        let mut p = base(&name, T0 + n);
        p.run = Some("r1");
        created(store.propose(&p).unwrap());
    }
    let mut p = base("9", T0 + 9);
    p.run = Some("r1");
    assert_eq!(
        store.propose(&p).unwrap(),
        Proposed::Capped { reason: "per_run" }
    );
    let mut other = base("10", T0 + 10);
    other.run = Some("r2");
    created(store.propose(&other).unwrap());
}

#[test]
fn five_a_day_for_each_bot_in_each_project() {
    let store = BotStore::in_memory_for_tests();
    for n in 0..5 {
        let name = n.to_string();
        let mut p = base(&name, T0 + n);
        p.bot = Some("scout");
        created(store.propose(&p).unwrap());
    }
    let mut sixth = base("5", T0 + 5);
    sixth.bot = Some("scout");
    assert_eq!(
        store.propose(&sixth).unwrap(),
        Proposed::Capped {
            reason: "per_bot_day"
        }
    );
    let mut elsewhere = base("6", T0 + 6);
    elsewhere.bot = Some("scout");
    elsewhere.project = "acme/other";
    created(store.propose(&elsewhere).unwrap());
    let mut tomorrow = base("7", T0 + DAY_MS);
    tomorrow.bot = Some("scout");
    created(store.propose(&tomorrow).unwrap());
}

#[test]
fn ten_an_hour_for_a_session_and_three_for_the_unverified() {
    let store = BotStore::in_memory_for_tests();
    for n in 0..10 {
        let name = format!("s{n}");
        let mut p = base(&name, T0 + n);
        p.session = Some("s1");
        created(store.propose(&p).unwrap());
    }
    let mut over = base("s10", T0 + 11);
    over.session = Some("s1");
    assert_eq!(
        store.propose(&over).unwrap(),
        Proposed::Capped {
            reason: "per_session_hour"
        }
    );
    let mut later = base("s11", T0 + 3_600_000);
    later.session = Some("s1");
    created(store.propose(&later).unwrap());
    for n in 0..3 {
        let name = format!("u{n}");
        let mut p = base(&name, T0 + n);
        p.unverified = true;
        created(store.propose(&p).unwrap());
    }
    let mut fourth = base("u3", T0 + 20);
    fourth.unverified = true;
    assert_eq!(
        store.propose(&fourth).unwrap(),
        Proposed::Capped {
            reason: "unverified_hour"
        }
    );
}

#[test]
fn the_twenty_first_open_proposal_is_counted_and_not_made() {
    let store = BotStore::in_memory_for_tests();
    for n in 0..20 {
        created(store.propose(&base(&format!("k{n}"), T0 + n)).unwrap());
    }
    assert_eq!(
        store.propose(&base("k20", T0 + 30)).unwrap(),
        Proposed::Counted {
            key: "issue:k20".to_string()
        }
    );
    assert_eq!(store.counted_proposals("acme/app", T0 + 30).unwrap(), 1);
    assert_eq!(store.list_items(Some("acme/app"), None).unwrap().len(), 20);
}

#[test]
fn six_children_and_one_level() {
    let store = BotStore::in_memory_for_tests();
    let parent = created(store.propose(&base("parent", T0)).unwrap());
    let mut kids = Vec::new();
    for n in 0..6 {
        let name = format!("c{n}");
        let mut p = base(&name, T0 + 1 + n);
        p.parent = Some(&parent);
        kids.push(created(store.propose(&p).unwrap()));
    }
    let mut seventh = base("c6", T0 + 10);
    seventh.parent = Some(&parent);
    assert_eq!(
        store.propose(&seventh).unwrap(),
        Proposed::Capped { reason: "children" }
    );
    let mut deep = base("deep", T0 + 11);
    deep.parent = Some(&kids[0]);
    assert_eq!(
        store.propose(&deep).unwrap(),
        Proposed::Capped { reason: "depth" }
    );
    let mut missing = base("lost", T0 + 12);
    missing.parent = Some("w-none");
    assert!(matches!(store.propose(&missing), Err(StoreError::Missing)));
}

#[test]
fn a_rejected_key_is_quiet_for_ninety_days() {
    let store = BotStore::in_memory_for_tests();
    let id = created(store.propose(&base("q", T0)).unwrap());
    store
        .apply_by(
            &id,
            ItemEvent::Closed,
            T0 + 10,
            None,
            &Actor::by("app").detail("rejected"),
        )
        .unwrap();
    assert!(matches!(
        store.propose(&base("q", T0 + 20)).unwrap(),
        Proposed::Quiet { .. }
    ));
    let edge = T0 + 10 + QUIET_DAYS * DAY_MS;
    assert!(matches!(
        store.propose(&base("q", edge - 1)).unwrap(),
        Proposed::Quiet { .. }
    ));
    let again = created(store.propose(&base("q", edge + 1)).unwrap());
    assert_ne!(again, id);
}

#[test]
fn a_closed_key_that_was_not_rejected_is_usable_at_once() {
    let store = BotStore::in_memory_for_tests();
    let id = created(store.propose(&base("z", T0)).unwrap());
    store.apply(&id, ItemEvent::Closed, T0 + 1, None).unwrap();
    let again = created(store.propose(&base("z", T0 + 2)).unwrap());
    assert_ne!(again, id);
}

#[test]
fn the_why_is_a_note_and_the_words_stay_with_the_item() {
    let store = BotStore::in_memory_for_tests();
    let mut p = base("w", T0);
    p.why = Some("because");
    let id = created(store.propose(&p).unwrap());
    let notes = store.notes(&id, Some("why")).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].text, "because");
    let item = store.get_item(&id).unwrap().unwrap();
    assert_eq!(item.organization, "personal");
    assert_eq!(item.proposed_by.as_deref(), Some("session:s1"));
}
