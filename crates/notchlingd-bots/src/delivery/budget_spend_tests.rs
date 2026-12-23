use super::*;
use notchling_engine::cost::ledger::Call;
use notchling_work::bots::cost::Found;
use notchling_work::bots::{Run, RunSession, WorkItem};
use notchling_work::delivery::budget::{held, standing, DAY_SECS};

const NOW: u64 = 1_798_020_000;

struct Calls {
    calls: Vec<Call>,
    complete: bool,
}

impl CallSource for Calls {
    fn calls_of(&self, sessions: &[String]) -> Option<Found> {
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

fn call(session: &str, tokens: u64, cost: f64) -> Call {
    Call {
        ts: NOW as f64,
        tool: "Claude Code".to_string(),
        session: session.to_string(),
        agent: "main".to_string(),
        sub: false,
        agent_type: None,
        model: "sonnet".to_string(),
        effort: None,
        input: tokens,
        output: 0,
        cache_read: 0,
        write_5m: 0,
        write_1h: 0,
        split: false,
        cost: Some(cost),
    }
}

fn add_run(store: &BotStore, project: &str, item: &str, session: &str, started_secs: u64) {
    let _ = store.insert_item(&WorkItem::new(item, project, "bug", "Fix", 1));
    let run = format!("run-{session}");
    store
        .start_run(&Run {
            id: run.clone(),
            item: Some(item.to_string()),
            trigger: None,
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: format!("k-{session}"),
            started: (started_secs * 1000) as i64,
            ended: None,
            outcome: None,
        })
        .unwrap();
    store
        .record_run_session(&RunSession {
            run,
            session: session.to_string(),
            tool: "claude".to_string(),
            pid: None,
            bound: 1,
        })
        .unwrap();
}

fn spend(store: Arc<BotStore>, calls: Vec<Call>, complete: bool) -> BotSpend {
    BotSpend::new(store, Arc::new(Calls { calls, complete }))
}

#[test]
fn spend_is_counted_per_project() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    add_run(&store, "a/one", "w1", "s1", NOW - 60);
    add_run(&store, "a/two", "w2", "s2", NOW - 60);
    let calls = vec![call("s1", 700, 1.5), call("s2", 9_000, 9.0)];
    let found = spend(store, calls, true);
    let one = found.uses("a/one", NOW).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].tokens, 700);
    assert_eq!(one[0].dollars, 1.5);
    let two = found.uses("a/two", NOW).unwrap();
    assert_eq!(two[0].tokens, 9_000);
    assert!(found.uses("a/none", NOW).unwrap().is_empty());
}

#[test]
fn runs_before_this_week_are_not_read() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    add_run(&store, "a/one", "w1", "s1", NOW - 8 * DAY_SECS);
    let found = spend(store, vec![call("s1", 700, 1.0)], true);
    assert!(found.uses("a/one", NOW).unwrap().is_empty());
}

#[test]
fn a_ledger_that_is_still_reading_is_unreadable_and_a_set_budget_holds() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    add_run(&store, "a/one", "w1", "s1", NOW - 60);
    let found = spend(store, vec![call("s1", 700, 1.0)], false);
    assert!(found.uses("a/one", NOW).is_none());
    let budget = notchling_work::delivery::budget::Budget {
        daily_tokens: 1,
        ..Default::default()
    };
    assert!(held(&budget, found.uses("a/one", NOW).as_deref(), NOW));
}

#[test]
fn counted_spend_feeds_the_standing() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    add_run(&store, "a/one", "w1", "s1", NOW - 60);
    let found = spend(store, vec![call("s1", 700, 1.0)], true);
    let uses = found.uses("a/one", NOW).unwrap();
    let budget = notchling_work::delivery::budget::Budget {
        daily_tokens: 700,
        ..Default::default()
    };
    assert!(standing(&budget, &uses, NOW).spent.is_some());
}
