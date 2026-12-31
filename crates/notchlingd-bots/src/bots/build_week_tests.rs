use super::*;
use notchling_engine::cost::ledger::Call;
use notchling_work::bots::cost::Found;
use notchling_work::bots::{Run, RunSession, WorkItem};

struct Calls(Vec<Call>);

impl CallSource for Calls {
    fn calls_of(&self, sessions: &[String]) -> Option<Found> {
        Some(Found {
            calls: self
                .0
                .iter()
                .filter(|c| sessions.contains(&c.session))
                .cloned()
                .collect(),
            complete: true,
        })
    }
}

fn call(session: &str, ts: f64, cost: f64) -> Call {
    Call {
        ts,
        tool: "Claude Code".to_string(),
        session: session.to_string(),
        agent: "main".to_string(),
        sub: false,
        agent_type: None,
        model: "sonnet".to_string(),
        effort: None,
        input: 10,
        output: 10,
        cache_read: 0,
        write_5m: 0,
        write_1h: 0,
        split: false,
        cost: Some(cost),
    }
}

fn store_with_run(started: i64) -> Arc<BotStore> {
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .insert_item(&WorkItem::new("w1", "p", "bug", "Fix", 1))
        .unwrap();
    store
        .start_run(&Run {
            id: "r1".to_string(),
            item: Some("w1".to_string()),
            trigger: None,
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: "k1".to_string(),
            started,
            ended: None,
            outcome: None,
        })
        .unwrap();
    store
        .record_run_session(&RunSession {
            run: "r1".to_string(),
            session: "s1".to_string(),
            tool: "claude".to_string(),
            pid: None,
            bound: 1,
        })
        .unwrap();
    store
}

fn usage(store: Arc<BotStore>, bot_cost: f64, total: f64) -> LedgerUsage {
    LedgerUsage::new(
        store,
        Arc::new(Calls(vec![call("s1", 10.0, bot_cost)])),
        Arc::new(move || total),
    )
}

#[test]
fn the_share_is_the_bot_runs_cost_over_the_weeks_total() {
    let now = 10 * WEEK_MS;
    let share = usage(store_with_run(now - 1_000), 2.0, 8.0)
        .share_of_week(now)
        .unwrap();
    assert!((share - 0.25).abs() < 1e-9);
}

#[test]
fn a_store_that_cannot_be_read_is_said_as_that() {
    let dir = std::env::temp_dir().join(format!("nl-week-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Arc::new(BotStore::open(&dir).unwrap());
    let db = rusqlite::Connection::open(dir.join(notchling_engine::store::DB_NAME)).unwrap();
    db.execute_batch("ALTER TABLE bot_runs RENAME TO away")
        .unwrap();
    let said = usage(store, 2.0, 8.0).share_of_week(10 * WEEK_MS);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        said,
        Err(BuildFailure {
            reason: "store_unread"
        })
    );
}

#[test]
fn a_run_older_than_a_week_and_an_empty_week_count_nothing() {
    let now = 10 * WEEK_MS;
    let old = usage(store_with_run(now - WEEK_MS - 1), 2.0, 8.0);
    assert_eq!(old.share_of_week(now).unwrap(), 0.0);
    let empty = usage(store_with_run(now - 1_000), 2.0, 0.0);
    assert_eq!(empty.share_of_week(now).unwrap(), 0.0);
    let over = usage(store_with_run(now - 1_000), 9.0, 3.0);
    assert_eq!(over.share_of_week(now).unwrap(), 1.0);
}
