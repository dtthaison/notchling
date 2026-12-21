use super::*;
use crate::bots::{ItemEvent, Run, WorkItem};
use std::sync::Mutex;

struct Fake {
    calls: Vec<Call>,
    complete: bool,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new(calls: Vec<Call>) -> Fake {
        Fake {
            calls,
            complete: true,
            asked: Mutex::new(Vec::new()),
        }
    }
}

impl CallSource for Fake {
    fn calls_of(&self, sessions: &[String]) -> Option<Found> {
        self.asked.lock().unwrap().push(sessions.to_vec());
        Some(Found {
            calls: self
                .calls
                .iter()
                .filter(|c| sessions.contains(&c.session))
                .cloned()
                .collect(),
            complete: self.complete,
        })
    }
}

fn call(session: &str, ts: f64, tokens: u64, cost: Option<f64>) -> Call {
    Call {
        ts,
        tool: "Claude Code".to_string(),
        session: session.to_string(),
        agent: "main".to_string(),
        sub: false,
        agent_type: None,
        model: "sonnet".to_string(),
        effort: None,
        input: tokens / 2,
        output: tokens - tokens / 2,
        cache_read: 0,
        write_5m: 0,
        write_1h: 0,
        split: false,
        cost,
    }
}

fn item(store: &BotStore, id: &str, project: &str) {
    let mut w = WorkItem::new(id, project, "bug", "Fix", 100);
    w.organization = "personal".to_string();
    store.insert_item(&w).expect("insert");
}

fn merge(store: &BotStore, id: &str) {
    for (event, at) in [
        (ItemEvent::QueuedLabel, 110),
        (ItemEvent::Started, 120),
        (ItemEvent::PlanReady, 130),
        (ItemEvent::PlanApproved, 140),
        (ItemEvent::BuildPassed, 150),
        (ItemEvent::Merged, 160),
    ] {
        store.apply(id, event, at, None).expect("apply");
    }
}

fn run(store: &BotStore, id: &str, item: &str, started: i64) {
    store
        .start_run(&Run {
            id: id.to_string(),
            item: Some(item.to_string()),
            trigger: None,
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: format!("key-{id}"),
            started,
            ended: None,
            outcome: None,
        })
        .expect("run");
}

fn bind(store: &BotStore, run: &str, session: &str) {
    store
        .record_run_session(&RunSession {
            run: run.to_string(),
            session: session.to_string(),
            tool: "claude".to_string(),
            pid: None,
            bound: 1,
        })
        .expect("bind");
}

fn delegate(store: &BotStore, run: &str, id: &str) {
    store
        .lock()
        .execute(
            "UPDATE bot_runs SET delegate = ?2, step = 'build' WHERE id = ?1",
            params![run, id],
        )
        .expect("delegate");
}

fn costs(store: &BotStore, fake: &Fake, id: &str) -> ItemCost {
    let found = store.cost_item(id).expect("read").expect("item");
    let (mut all, _) = item_costs(store, fake, &[found]).expect("costs");
    all.remove(0)
}

#[test]
fn a_run_joins_its_sessions_and_its_delegate_id_to_the_ledger() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    bind(&store, "r1", "s1");
    bind(&store, "r1", "s2");
    delegate(&store, "r1", "d1");
    let fake = Fake::new(vec![
        call("s1", 2.0, 100, Some(0.5)),
        call("s2", 3.0, 200, Some(0.25)),
        call("d1", 4.0, 300, Some(1.0)),
        call("other", 5.0, 999, Some(9.0)),
    ]);
    let got = costs(&store, &fake, "w1");
    assert_eq!(got.runs.len(), 1);
    let first = &got.runs[0];
    assert_eq!(first.calls, 3);
    assert_eq!(first.tokens, 600);
    assert!((first.units - 1.75).abs() < 1e-9);
    assert_eq!(first.source, SOURCE_LEDGER);
    assert_eq!(first.step.as_deref(), Some("build"));
    assert_eq!(first.used, vec!["sonnet".to_string()]);
    let asked = fake.asked.lock().unwrap();
    assert_eq!(asked[0], vec!["d1", "s1", "s2"]);
}

#[test]
fn units_add_up_per_item_and_are_kept_on_the_rows() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    run(&store, "r2", "w1", 2_000);
    bind(&store, "r1", "s1");
    bind(&store, "r2", "s2");
    let fake = Fake::new(vec![
        call("s1", 2.0, 100, Some(0.5)),
        call("s2", 3.0, 50, Some(0.25)),
        call("s2", 3.5, 50, None),
    ]);
    let got = costs(&store, &fake, "w1");
    assert!((got.units - 0.75).abs() < 1e-9);
    assert_eq!(got.tokens, 200);
    assert_eq!(got.unpriced, 1);
    let rows = store.run_rows_of_items(&["w1".to_string()]).expect("rows");
    assert_eq!(rows[0].units, Some(0.5));
    assert_eq!(rows[1].units, Some(0.25));
    let units: f64 = store
        .lock()
        .query_row("SELECT units FROM work_items WHERE id = 'w1'", [], |r| {
            r.get(0)
        })
        .expect("units");
    assert!((units - 0.75).abs() < 1e-9);
}

#[test]
fn a_session_shared_by_two_runs_is_counted_once() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    run(&store, "r2", "w1", 5_000);
    bind(&store, "r1", "s1");
    bind(&store, "r2", "s1");
    let fake = Fake::new(vec![
        call("s1", 2.0, 100, Some(1.0)),
        call("s1", 6.0, 100, Some(2.0)),
    ]);
    let got = costs(&store, &fake, "w1");
    assert_eq!(got.runs[0].calls, 1);
    assert_eq!(got.runs[1].calls, 1);
    assert!((got.units - 3.0).abs() < 1e-9);
}

#[test]
fn once_the_ledger_has_pruned_the_calls_the_recorded_units_stay() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    bind(&store, "r1", "s1");
    let first = Fake::new(vec![call("s1", 2.0, 100, Some(0.5))]);
    assert!((costs(&store, &first, "w1").units - 0.5).abs() < 1e-9);
    let pruned = Fake::new(Vec::new());
    let got = costs(&store, &pruned, "w1");
    assert!((got.units - 0.5).abs() < 1e-9);
    assert_eq!(got.runs[0].source, SOURCE_RECORDED);
    assert_eq!(got.runs[0].tokens, 0);
}

#[test]
fn a_run_with_no_session_and_no_record_costs_nothing_and_says_so() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    let fake = Fake::new(vec![call("s1", 2.0, 100, Some(0.5))]);
    let got = costs(&store, &fake, "w1");
    assert_eq!(got.runs[0].source, SOURCE_NONE);
    assert_eq!(got.units, 0.0);
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[test]
fn the_mean_per_merged_pr_leaves_out_open_and_closed_unmerged_items() {
    let store = BotStore::in_memory_for_tests();
    for id in ["m1", "m2", "open", "closed"] {
        item(&store, id, "p");
        run(&store, &format!("r-{id}"), id, 1_000);
        bind(&store, &format!("r-{id}"), &format!("s-{id}"));
    }
    merge(&store, "m1");
    merge(&store, "m2");
    store
        .apply("closed", ItemEvent::Closed, 300, None)
        .expect("close");
    let fake = Fake::new(vec![
        call("s-m1", 2.0, 100, Some(1.0)),
        call("s-m2", 2.0, 300, Some(3.0)),
        call("s-open", 2.0, 1000, Some(10.0)),
        call("s-closed", 2.0, 2000, Some(20.0)),
    ]);
    let all = store.cost_items(Some("p"), None).expect("items");
    assert_eq!(all.len(), 4);
    let merged: Vec<&str> = all
        .iter()
        .filter(|i| i.merged)
        .map(|i| i.id.as_str())
        .collect();
    assert_eq!(merged.len(), 2);
    assert!(merged.contains(&"m1") && merged.contains(&"m2"));
    let (costed, complete) = item_costs(&store, &fake, &all).expect("costs");
    assert!(complete);
    let mean = mean_per_merged(&costed);
    assert_eq!(mean.merged, 2);
    assert!((mean.units - 2.0).abs() < 1e-9);
    assert_eq!(mean.tokens, 200);
    assert!((mean.total_units - 4.0).abs() < 1e-9);
}

#[test]
fn a_done_item_that_was_not_merged_is_not_counted_as_a_merged_pr() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "split", "p");
    store
        .lock()
        .execute(
            "UPDATE work_items SET state = 'done' WHERE id = 'split'",
            [],
        )
        .expect("done");
    let all = store.cost_items(None, None).expect("items");
    assert!(!all[0].merged);
    assert_eq!(mean_per_merged(&[]), MergedMean::default());
}

#[test]
fn since_keeps_only_items_with_activity_after_it_and_project_narrows() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "a", "p");
    item(&store, "b", "q");
    store
        .lock()
        .execute("UPDATE work_items SET updated_ms = 5000 WHERE id = 'b'", [])
        .expect("touch");
    assert_eq!(store.cost_items(None, Some(1000)).expect("items").len(), 1);
    assert_eq!(store.cost_items(None, None).expect("items").len(), 2);
    assert_eq!(store.cost_items(Some("p"), None).expect("items").len(), 1);
}

#[test]
fn an_incomplete_ledger_scan_is_reported() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "r1", "w1", 1_000);
    bind(&store, "r1", "s1");
    let mut fake = Fake::new(vec![call("s1", 2.0, 10, Some(0.1))]);
    fake.complete = false;
    let found = store.cost_item("w1").expect("read").expect("item");
    let (_, complete) = item_costs(&store, &fake, &[found]).expect("costs");
    assert!(!complete);
}

#[test]
fn units_since_adds_only_runs_started_after_the_cut() {
    let store = BotStore::in_memory_for_tests();
    item(&store, "w1", "p");
    run(&store, "old", "w1", 1_000);
    run(&store, "new", "w1", 5_000);
    bind(&store, "old", "s-old");
    bind(&store, "new", "s-new");
    let fake = Fake::new(vec![
        call("s-old", 2.0, 100, Some(4.0)),
        call("s-new", 6.0, 100, Some(0.5)),
    ]);
    let got = units_since(&store, &fake, 2_000).expect("units");
    assert!((got - 0.5).abs() < 1e-9);
    assert_eq!(units_since(&store, &fake, 9_000).expect("none"), 0.0);
}
