use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn a_desktop_app_conversation_is_removed_and_its_files_stay() {
    let w = world("remove");
    let id = format!("agy:{OURS}");
    let file = w
        .base
        .join("antigravity/conversations")
        .join(format!("{OURS}.db"));
    w.ops.remove_session(&json!({"id": id})).unwrap();
    assert!(!ids(&w.ops.call(SESSIONS, &json!({})).unwrap()).contains(&id));
    assert!(file.is_file());
}

#[test]
fn a_desktop_app_conversation_that_runs_is_not_removed() {
    let w = world("remove-running");
    rusqlite::Connection::open(w.base.join("antigravity").join(summaries::DB_NAME))
        .unwrap()
        .execute(
            "UPDATE conversation_summaries SET status = 'CASCADE_RUN_STATUS_RUNNING' \
             WHERE conversation_id = ?1",
            [OURS],
        )
        .unwrap();
    let open = Arc::new(AtomicBool::new(true));
    let app_is_open = open.clone();
    w.ops.app.set_held(Arc::new(move || {
        (!app_is_open.load(Ordering::SeqCst)).then(HashSet::new)
    }));
    let id = format!("agy:{OURS}");
    let e = w.ops.remove_session(&json!({"id": id})).unwrap_err();
    assert_eq!(e.message, "Stop this session before removing it.");
    open.store(false, Ordering::SeqCst);
    assert!(!w.ops.runs(&id));
    w.ops.remove_session(&json!({"id": id})).unwrap();
}
