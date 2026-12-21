use super::*;
use crate::bots::State;
use serde_json::json;

const T0: i64 = 100 * 86_400_000;

fn store_with_item() -> (BotStore, WorkItem) {
    let store = BotStore::in_memory_for_tests();
    let mut item = WorkItem::new("w-1", "acme/app", "bug", "t", T0);
    item.state = State::Building;
    item.organization = "personal".to_string();
    store.insert_item(&item).unwrap();
    (store, item)
}

fn ctx<'a>(item: &'a WorkItem, run: Option<&'a str>, now: i64) -> Context<'a> {
    Context {
        item,
        run,
        bot: Some("builder"),
        by: "run:r1",
        now,
    }
}

#[test]
fn it_parses_every_field() {
    let data = json!({
        "spec": {"v": 1},
        "tasks": [{"title": "one"}, {"title": "two", "status": "done"}],
        "proposals": [{"kind": "bug", "title": "A bug", "why": "because",
            "where": ["crates/a.rs"], "subject": {"type": "issue", "ref": "#4"}}],
        "notes": ["a note"]
    });
    let parsed = parse(&data).unwrap();
    assert_eq!(parsed.tasks.len(), 2);
    assert_eq!(parsed.tasks[1].1, Some(TaskStatus::Done));
    assert_eq!(
        parsed.proposals[0].subject,
        Some(("issue".into(), "#4".into()))
    );
    assert_eq!(parsed.notes, vec!["a note".to_string()]);
    assert!(parsed.spec.is_some());
}

#[test]
fn it_refuses_what_is_out_of_bounds() {
    let long = "x".repeat(401);
    for data in [
        json!([]),
        json!({"tasks": "no"}),
        json!({"tasks": [{"title": ""}]}),
        json!({"tasks": [{"title": "t", "status": "weird"}]}),
        json!({"notes": [long]}),
        json!({"notes": ["a", "b", "c", "d", "e", "f"]}),
        json!({"proposals": [{"kind": "other", "title": "t"}]}),
        json!({"proposals": [{"kind": "bug", "title": "t", "where": ["../x"]}]}),
        json!({"proposals": [{"kind": "bug", "title": "t", "where": ["/abs"]}]}),
        json!({"proposals": [{"kind": "bug", "title": "t", "subject": {"type": "t", "ref": "x"}}]}),
        json!({"spec": "text"}),
    ] {
        assert!(parse(&data).is_err(), "{data}");
    }
    let big = json!({"notes": [], "spec": {"x": "y".repeat(DATA_BYTES)}});
    assert_eq!(parse(&big), Err("too_big"));
    let many: Vec<Value> = (0..21).map(|n| json!({"title": format!("t{n}")})).collect();
    assert!(parse(&json!({"tasks": many})).is_err());
}

#[test]
fn it_applies_tasks_notes_and_proposals_and_changes_no_state() {
    let (store, item) = store_with_item();
    let parsed = parse(&json!({
        "tasks": [{"title": "one"}],
        "notes": ["n1"],
        "proposals": [{"kind": "bug", "title": "Found", "subject": {"type": "issue", "ref": "9"}}]
    }))
    .unwrap();
    let applied = store
        .apply_result(&ctx(&item, Some("r1"), T0 + 1), &parsed)
        .unwrap();
    assert_eq!((applied.tasks, applied.notes), (1, 1));
    assert!(matches!(applied.proposals[0], Proposed::Created { .. }));
    assert_eq!(store.list_tasks("w-1").unwrap().len(), 1);
    assert_eq!(
        store.get_item("w-1").unwrap().unwrap().state,
        State::Building
    );
    let again = store
        .apply_result(&ctx(&item, Some("r1"), T0 + 2), &parsed)
        .unwrap();
    assert!(matches!(
        again.proposals[0],
        Proposed::Duplicate { seen: 2, .. }
    ));
    assert_eq!(store.list_items(Some("acme/app"), None).unwrap().len(), 2);
}

#[test]
fn it_holds_the_caps_of_the_ops() {
    let (store, item) = store_with_item();
    for n in 0..3 {
        let parsed = parse(&json!({"proposals": [
            {"kind": "bug", "title": format!("p{n}")}]}))
        .unwrap();
        store
            .apply_result(&ctx(&item, Some("r1"), T0 + n), &parsed)
            .unwrap();
    }
    let parsed = parse(&json!({"proposals": [{"kind": "bug", "title": "fourth"}]})).unwrap();
    let applied = store
        .apply_result(&ctx(&item, Some("r1"), T0 + 9), &parsed)
        .unwrap();
    assert_eq!(
        applied.proposals,
        vec![Proposed::Capped { reason: "per_run" }]
    );
    let tasks: Vec<Value> = (0..20).map(|n| json!({"title": format!("t{n}")})).collect();
    let parsed = parse(&json!({"tasks": tasks})).unwrap();
    store
        .apply_result(&ctx(&item, None, T0 + 10), &parsed)
        .unwrap();
    let more = parse(&json!({"tasks": [{"title": "extra"}]})).unwrap();
    let applied = store
        .apply_result(&ctx(&item, None, T0 + 11), &more)
        .unwrap();
    assert_eq!(applied.tasks, 0);
    assert_eq!(store.list_tasks("w-1").unwrap().len(), 20);
}
