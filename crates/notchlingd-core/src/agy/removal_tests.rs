use super::*;
use crate::agy_ops::tests::{civil, rig, Rig, ROW, SESSION};
use crate::agy_programs::Held;
use notchling_engine::removed_sessions::Removed;
use notchling_engine::tools::agy::elsewhere::Holder;
use rusqlite::Connection;
use std::collections::HashSet;

fn listed(rig: &Rig) -> bool {
    let sessions = rig.call(SESSIONS, json!({})).unwrap();
    sessions.as_array().unwrap().iter().any(|s| s["id"] == ROW)
}

fn used_at(rig: &Rig, secs: f64) {
    let secs = secs as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil(days);
    let when = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.000000+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
    Connection::open(rig.root.join(summaries::DB_NAME))
        .unwrap()
        .execute(
            "UPDATE conversation_summaries SET last_modified_time = ?1 WHERE conversation_id = ?2",
            rusqlite::params![when, SESSION],
        )
        .unwrap();
}

fn index(rig: &Rig, set: &str) {
    let update = format!("UPDATE conversation_summaries SET {set} WHERE conversation_id = ?1");
    Connection::open(rig.root.join(summaries::DB_NAME))
        .unwrap()
        .execute(&update, [SESSION])
        .unwrap();
}

fn programs(rig: &Rig, holding: &[&str]) {
    let holding: HashSet<String> = holding.iter().map(|id| id.to_string()).collect();
    let look: Held = Arc::new(move || Some(holding.clone()));
    rig.ops.set_programs(Programs {
        cli: look.clone(),
        app: look,
    });
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn remove(rig: &Rig) -> Result<Value, ApiError> {
    rig.ops.remove_session(&json!({"id": ROW}))
}

#[test]
fn a_removed_session_leaves_the_lists_and_antigravity_keeps_it() {
    let r = rig(true);
    std::fs::remove_dir_all(&r.folder).unwrap();
    let store = r.root.join(summaries::DB_NAME);
    let before = std::fs::read(&store).unwrap();
    assert!(listed(&r));
    assert_eq!(remove(&r).unwrap(), json!({"removed": true}));
    assert!(!listed(&r));
    assert!(r.ops.titles()().is_empty());
    assert_eq!(std::fs::read(&store).unwrap(), before);
    assert!(Removed::read(&r.data).hides(ROW, 0.0, None));
    let told = r.room.named(topics::SESSION_CHANGED);
    assert!(told.iter().any(|e| e["deleted"] == true && e["id"] == ROW));
    assert_eq!(remove(&r).unwrap_err().message, "No such session.");
}

#[test]
fn a_removed_session_comes_back_when_it_is_used_again() {
    let r = rig(true);
    remove(&r).unwrap();
    assert!(!listed(&r));
    used_at(&r, now_secs() + 60.0);
    index(&r, "step_count = 6");
    until("the session stayed away", || listed(&r));
    assert_eq!(r.ops.titles()().len(), 1);
    assert_eq!(remove(&r).unwrap(), json!({"removed": true}));
}

#[test]
fn a_removed_session_stays_away_when_antigravity_only_rewrites_its_index() {
    let r = rig(true);
    remove(&r).unwrap();
    let later = now_secs() + 60.0;
    used_at(&r, later);
    until("the rewrite was not read", || {
        r.ops.rows().iter().any(|row| row.modified > later - 5.0)
    });
    assert!(!listed(&r));
    assert!(r.ops.titles()().is_empty());
}

#[test]
fn a_session_the_index_calls_running_with_no_program_is_removed() {
    let r = rig(true);
    index(&r, "status = 'CASCADE_RUN_STATUS_RUNNING'");
    programs(&r, &[]);
    assert!(!r.ops.runs(ROW));
    assert_eq!(remove(&r).unwrap(), json!({"removed": true}));
}

#[test]
fn a_session_a_program_holds_is_not_removed() {
    let r = rig(true);
    index(&r, "status = 'CASCADE_RUN_STATUS_RUNNING'");
    programs(&r, &[SESSION]);
    assert!(r.ops.runs(ROW));
    let e = remove(&r).unwrap_err();
    assert_eq!(e.message, "Stop this session before removing it.");
    assert!(listed(&r));
}

#[test]
fn a_session_notchling_holds_open_is_closed_and_removed() {
    let r = rig(true);
    r.loaded();
    assert_eq!(remove(&r).unwrap(), json!({"removed": true}));
    assert!(!r.ops.runner.is_open(SESSION));
    assert!(!listed(&r));
}

#[test]
fn a_session_another_process_runs_is_not_removed() {
    let r = rig(true);
    r.ops.elsewhere().set_finder(
        Arc::new(|session: &str| {
            (session == SESSION).then_some(Holder {
                pid: 64_817,
                delegation: false,
            })
        }),
        Duration::from_millis(20),
    );
    assert!(r.ops.runs(ROW));
    let e = remove(&r).unwrap_err();
    assert_eq!(e.message, "Stop this session before removing it.");
    assert!(listed(&r));
    assert_eq!(Removed::read(&r.data), Removed::default());
}
