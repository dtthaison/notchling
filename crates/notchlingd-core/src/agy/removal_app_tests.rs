use super::*;
use notchling_engine::tools::agy::app_store;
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

#[test]
fn a_conversation_both_stores_list_stays_removed_though_their_counts_differ() {
    let w = world("remove-both");
    let cli = w.base.join("antigravity-cli");
    std::fs::create_dir_all(&cli).unwrap();
    std::fs::copy(
        w.base.join("antigravity").join(summaries::DB_NAME),
        cli.join(summaries::DB_NAME),
    )
    .unwrap();
    rusqlite::Connection::open(cli.join(summaries::DB_NAME))
        .unwrap()
        .execute(
            "UPDATE conversation_summaries SET step_count = 99 WHERE conversation_id = ?1",
            [OURS],
        )
        .unwrap();
    let id = format!("agy:{OURS}");
    w.ops.remove_session(&json!({"id": id})).unwrap();
    let removals = w.ops.removals().unwrap();
    let now = now_secs();
    let copies = w.base.join("lists");
    for rows in [
        summaries::rows_cached(&cli, &copies, now, Duration::ZERO),
        app_store::rows_cached(&cli, &copies, now, Duration::ZERO),
    ] {
        assert!(rows.iter().any(|row| row.id == OURS));
        let counted = rows.iter().map(|row| (row.row_id(), row.steps));
        assert!(removals.seen(counted, i64::MAX).hides(&id));
    }
}

fn both_stores(tag: &str) -> (World, PathBuf, PathBuf) {
    let w = world(tag);
    let app = w.base.join("antigravity");
    let cli = w.base.join("antigravity-cli");
    std::fs::create_dir_all(&cli).unwrap();
    std::fs::copy(app.join(summaries::DB_NAME), cli.join(summaries::DB_NAME)).unwrap();
    (w, cli, app)
}

fn count(root: &Path, steps: &str) {
    let update = "UPDATE conversation_summaries SET step_count = ?1 WHERE conversation_id = ?2";
    rusqlite::Connection::open(root.join(summaries::DB_NAME))
        .unwrap()
        .execute(update, rusqlite::params![steps, OURS])
        .unwrap();
}

fn still_removed(w: &World) -> bool {
    let removals = w.ops.removals().unwrap();
    let cli = w.base.join("antigravity-cli");
    let copies = w.base.join("lists");
    let now = now_secs();
    let lists = [
        summaries::rows_cached(&cli, &copies, now, Duration::ZERO),
        app_store::rows_cached(&cli, &copies, now, Duration::ZERO),
    ];
    let mut hidden = true;
    for rows in lists {
        assert!(rows.iter().any(|row| row.id == OURS));
        let counted = rows.iter().map(|row| (row.row_id(), row.steps));
        hidden = removals
            .seen(counted, i64::MAX)
            .hides(&format!("agy:{OURS}"));
    }
    hidden
}

#[test]
fn a_store_whose_count_could_not_be_read_at_removal_does_not_end_it() {
    let (w, cli, app) = both_stores("remove-one-uncounted");
    count(&cli, "40");
    count(&app, "unreadable");
    w.ops
        .remove_session(&json!({"id": format!("agy:{OURS}")}))
        .unwrap();
    count(&app, "38");
    assert!(still_removed(&w));
    count(&app, "39");
    assert!(!still_removed(&w));
}

#[test]
fn with_no_count_at_removal_each_store_gives_its_own_first_one() {
    let (w, cli, app) = both_stores("remove-none-counted");
    count(&cli, "unreadable");
    count(&app, "unreadable");
    w.ops
        .remove_session(&json!({"id": format!("agy:{OURS}")}))
        .unwrap();
    count(&cli, "40");
    count(&app, "38");
    assert!(still_removed(&w));
    assert!(still_removed(&w));
    count(&cli, "41");
    assert!(!still_removed(&w));
}
