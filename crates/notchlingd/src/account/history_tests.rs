use super::DbSwitches;
use crate::providers_record::{LastSwitched, Unread};
use notchling_engine::activity::{ActivityRow, EventsDb};
use notchling_engine::cost::account_log::AccountSwitches;
use notchling_events::kinds::choices::Provider;
use std::sync::{Arc, Mutex};

fn switched(seq: u64, ts: i64, provider: &str, to: &str, outcome: &str) -> ActivityRow {
    let mut row = ActivityRow::blank(seq, ts, "account.switched");
    row.outcome = outcome.to_owned();
    row.f = serde_json::json!({"provider": provider, "to": to, "cause": "user"}).to_string();
    row
}

#[test]
fn before_the_log_is_open_there_is_nothing() {
    assert!(DbSwitches::new().switches().is_empty());
}

#[test]
fn a_log_that_is_not_open_is_unread_and_not_empty() {
    let history = DbSwitches::new();
    assert_eq!(history.last(Provider::Claude), Err(Unread));
    assert_eq!(history.recorded(), None);
    history.set(Arc::new(Mutex::new(EventsDb::memory().unwrap())));
    assert_eq!(history.last(Provider::Claude), Ok(None));
    assert_eq!(history.recorded(), Some(Vec::new()));
}

#[test]
fn a_missing_file_is_an_empty_history_and_one_not_open_is_unread() {
    let file = std::env::temp_dir().join(format!("nl-history-file-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let history = DbSwitches::over(file.clone());
    assert_eq!(history.last(Provider::Claude), Ok(None));
    assert_eq!(history.recorded(), Some(Vec::new()));
    std::fs::write(&file, "not open").unwrap();
    assert_eq!(history.last(Provider::Claude), Err(Unread));
    assert_eq!(history.recorded(), None);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn the_rows_come_back_oldest_first_for_claude_only() {
    let mut db = EventsDb::memory().unwrap();
    db.insert(&[
        switched(2, 2_000, "claude", "b", "ok"),
        switched(1, 1_000, "claude", "a", "ok"),
        switched(3, 3_000, "codex", "x", "ok"),
        switched(4, 4_000, "claude", "c", "failed"),
        ActivityRow::blank(5, 5_000, "session.reply"),
    ])
    .unwrap();
    let history = DbSwitches::new();
    history.set(Arc::new(Mutex::new(db)));
    let entries = history.switches();
    let seen: Vec<(f64, &str)> = entries.iter().map(|e| (e.at, e.id.as_str())).collect();
    assert_eq!(seen, [(1.0, "a"), (2.0, "b")]);
}

#[test]
fn rows_of_another_tool_never_push_claudes_out() {
    let mut db = EventsDb::memory().unwrap();
    let mut rows = vec![
        switched(1, 1_000, "claude", "a", "ok"),
        switched(2, 2_000, "claude", "b", "ok"),
    ];
    rows.extend((0..10_001).map(|n| switched(3 + n, 3_000 + n as i64, "codex", "x", "ok")));
    db.insert(&rows).unwrap();
    let history = DbSwitches::new();
    history.set(Arc::new(Mutex::new(db)));
    let ids: Vec<String> = history.switches().into_iter().map(|e| e.id).collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn other_tools_rows_between_claudes_change_nothing_and_each_tool_has_its_own_last() {
    let claude = [
        switched(1, 1_000, "claude", "a", "ok"),
        switched(3, 3_000, "claude", "b", "ok"),
    ];
    let history_of = |rows: &[ActivityRow]| {
        let mut db = EventsDb::memory().unwrap();
        db.insert(rows).unwrap();
        let history = DbSwitches::new();
        history.set(Arc::new(Mutex::new(db)));
        history
    };
    let seen = |history: &DbSwitches| -> Vec<(f64, String)> {
        let entries = history.switches();
        entries.into_iter().map(|e| (e.at, e.id)).collect()
    };
    let mut mixed = claude.to_vec();
    mixed.extend([
        switched(2, 2_000, "codex", "x", "ok"),
        switched(4, 4_000, "codex", "y", "ok"),
        switched(5, 5_000, "agy", "z", "ok"),
    ]);
    let history = history_of(&mixed);
    assert_eq!(seen(&history), seen(&history_of(&claude)));
    assert_eq!(
        history.last(Provider::Claude).unwrap().as_deref(),
        Some("b")
    );
    assert_eq!(history.last(Provider::Codex).unwrap().as_deref(), Some("y"));
    assert_eq!(history.last(Provider::Agy).unwrap().as_deref(), Some("z"));
    assert_eq!(history.last(Provider::ClaudeDesktop), Ok(None));
}
