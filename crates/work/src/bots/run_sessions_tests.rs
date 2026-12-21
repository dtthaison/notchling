use super::*;

fn row(run: &str, session: &str, bound: i64) -> RunSession {
    RunSession {
        run: run.to_string(),
        session: session.to_string(),
        tool: "claude".to_string(),
        pid: Some(4242),
        bound,
    }
}

#[test]
fn a_binding_is_kept_for_display_and_read_back_by_run_and_by_session() {
    let s = BotStore::in_memory_for_tests();
    s.record_run_session(&row("r1", "s1", 10)).expect("record");
    s.record_run_session(&row("r2", "s1", 20)).expect("record");
    s.record_run_session(&row("r1", "s2", 30)).expect("record");
    let r1 = s.run_sessions("r1").expect("rows");
    assert_eq!(r1.len(), 2);
    assert_eq!(r1[0].session, "s1");
    assert_eq!(r1[0].pid, Some(4242));
    assert_eq!(s.runs_of_session("s1").expect("runs"), vec!["r1", "r2"]);
    assert!(s.run_sessions("nope").expect("none").is_empty());
}

#[test]
fn binding_the_same_session_again_updates_the_row() {
    let s = BotStore::in_memory_for_tests();
    s.record_run_session(&row("r1", "s1", 10)).expect("record");
    let mut again = row("r1", "s1", 99);
    again.pid = None;
    s.record_run_session(&again).expect("record");
    let rows = s.run_sessions("r1").expect("rows");
    assert_eq!(rows, vec![again]);
}
