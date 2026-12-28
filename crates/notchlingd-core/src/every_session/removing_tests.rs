use super::*;
use crate::agy_ops::tests::{rig, Rig, ROW, SESSION};
use rusqlite::Connection;

fn kept_over(r: &Rig) -> EverySession {
    let every = EverySession::over(Roots {
        codex_sessions: PathBuf::new(),
        agent_home: PathBuf::new(),
        within_days: None,
        agy_root: r.root.clone(),
        agy_copy_dir: r.data.join("kept"),
        agy_programs: Programs::unknown(),
        data_dir: r.data.clone(),
    });
    every.attach_agy(r.ops.clone());
    every
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_millis() as i64
}

fn listed(every: &EverySession, later: i64) -> bool {
    let rows = every.agents_now(ANTIGRAVITY, now_ms() + later * 60_000);
    rows.iter().any(|a| a.id == ROW)
}

fn index(r: &Rig, set: &str) {
    let update = format!("UPDATE conversation_summaries SET {set} WHERE conversation_id = ?1");
    Connection::open(r.root.join("conversation_summaries.db"))
        .unwrap()
        .execute(&update, [SESSION])
        .unwrap();
}

fn rewritten(r: &Rig, steps: &str) {
    let when = "strftime('%Y-%m-%d %H:%M:%S.000000+00:00', 'now', '+90 seconds')";
    index(
        r,
        &format!("step_count = {steps}, last_modified_time = {when}"),
    );
}

fn removed(r: &Rig) -> EverySession {
    let every = kept_over(r);
    assert!(listed(&every, 0));
    r.ops.remove_session(&json!({"id": ROW})).unwrap();
    assert!(!listed(&every, 1));
    every
}

#[test]
fn a_removed_session_stays_away_while_its_count_cannot_be_read() {
    let r = rig(true);
    let every = removed(&r);
    rewritten(&r, "NULL");
    assert!(!listed(&every, 2));
    rewritten(&r, "4");
    assert!(!listed(&every, 3));
}

#[test]
fn a_removal_without_a_count_takes_the_first_one_read() {
    let r = rig(true);
    index(&r, "step_count = NULL");
    let every = removed(&r);
    rewritten(&r, "4");
    assert!(!listed(&every, 2));
    rewritten(&r, "6");
    assert!(listed(&every, 3));
}

#[test]
fn a_session_shown_again_is_no_longer_removed() {
    let r = rig(true);
    let every = removed(&r);
    index(&r, "step_count = 2");
    assert!(listed(&every, 2));
    index(&r, "step_count = 4");
    assert!(listed(&every, 3));
}

#[test]
fn after_a_removal_a_list_with_nothing_changed_reads_no_store() {
    let r = rig(true);
    let every = kept_over(&r);
    let now = now_ms();
    let ids = || every.agents_now(ANTIGRAVITY, now);
    assert_eq!(ids().len(), 1);
    r.ops.remove_session(&json!({"id": ROW})).unwrap();
    assert!(ids().is_empty());
    let copies = [r.data.join("kept"), r.copies.clone()];
    for dir in &copies {
        let _ = std::fs::remove_dir_all(dir);
    }
    assert!(ids().is_empty());
    for dir in &copies {
        assert!(!dir.join("summaries.db").exists(), "{}", dir.display());
    }
}

#[test]
fn a_queued_message_puts_it_back_when_it_is_delivered() {
    let r = rig(true);
    let every = removed(&r);
    let _ = r.ops.deliver("job-1", SESSION, "go on");
    assert!(listed(&every, 2));
    assert!(every.removed_row(ROW).is_none());
}

#[test]
fn a_message_to_a_removed_session_puts_it_back_on_the_list() {
    let r = rig(true);
    let every = removed(&r);
    assert_eq!(every.removed(ROW).map(|a| a.id), Some(ROW.to_string()));
    r.call(crate::agy_ops::SEND, json!({"id": ROW, "text": "go on"}))
        .unwrap();
    assert!(listed(&every, 2));
    assert!(every.removed(ROW).is_none());
}
