use super::*;
use crate::agy_ops::tests::{civil, rig, Rig, ROW, SESSION};
use notchling_engine::tools::agy::elsewhere::Holder;
use rusqlite::Connection;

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
    assert!(Removed::read(&r.data).hides(ROW, 0.0));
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
    let end = Instant::now() + Duration::from_secs(10);
    while !listed(&r) {
        assert!(Instant::now() < end, "the session stayed away");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(r.ops.titles()().len(), 1);
    assert_eq!(remove(&r).unwrap(), json!({"removed": true}));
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
