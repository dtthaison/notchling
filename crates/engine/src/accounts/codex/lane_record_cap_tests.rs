use super::store::lane::{
    bound_record, read_record, record_turn, session_account, set_session_account, LaneRecord,
    SessionLane, MAX_SESSIONS, MAX_TURNS,
};
use std::fs;
use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn setup(tag: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("nl-lane-cap-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    Dir(root)
}

fn fill(data: &std::path::Path) {
    for i in 0..MAX_SESSIONS {
        set_session_account(data, &format!("s-{i}"), "acct-a").unwrap();
    }
}

#[test]
fn set_session_account_refuses_513th_record_without_dropping_oldest() {
    let dir = setup("set-full");
    fill(&dir.0);
    let err = set_session_account(&dir.0, "s-512", "acct-b");
    assert!(err.is_err(), "expected refusal when full, got {err:?}");
    assert_eq!(
        session_account(&dir.0, "s-0").unwrap().as_deref(),
        Some("acct-a")
    );
    assert_eq!(session_account(&dir.0, "s-512").unwrap(), None);
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);
}

#[test]
fn record_turn_refuses_513th_record_without_dropping_oldest() {
    let dir = setup("turn-full");
    fill(&dir.0);
    let err = record_turn(&dir.0, "s-512", "acct-b");
    assert!(err.is_err(), "expected refusal when full, got {err:?}");
    assert_eq!(
        session_account(&dir.0, "s-0").unwrap().as_deref(),
        Some("acct-a")
    );
    assert_eq!(session_account(&dir.0, "s-512").unwrap(), None);
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);
}

#[test]
fn updating_existing_record_succeeds_when_full() {
    let dir = setup("update-full");
    fill(&dir.0);
    set_session_account(&dir.0, "s-0", "acct-c").unwrap();
    assert_eq!(
        session_account(&dir.0, "s-0").unwrap().as_deref(),
        Some("acct-c")
    );
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);
}

#[test]
fn bound_record_keeps_all_sessions_while_trimming_turns() {
    let sessions = (0..(MAX_SESSIONS + 3))
        .map(|i| SessionLane {
            session: format!("s-{i}"),
            account: "acct-a".into(),
            turns: (0..(MAX_TURNS + 2)).map(|t| format!("a-{t}")).collect(),
            ..SessionLane::default()
        })
        .collect();
    let bounded = bound_record(LaneRecord {
        version: 1,
        sessions,
        ..LaneRecord::default()
    });
    assert_eq!(bounded.sessions.len(), MAX_SESSIONS + 3);
    assert_eq!(bounded.sessions[0].turns.len(), MAX_TURNS);
}

#[test]
fn set_session_account_pruning_forgets_missing_sessions_before_refusing() {
    use super::store::lane::set_session_account_pruning;
    let dir = setup("prune-full");
    let shared_sessions = dir.0.join("sessions");
    let day = shared_sessions.join("2026/11/08");
    fs::create_dir_all(&day).unwrap();
    for i in 1..MAX_SESSIONS {
        let id = format!("s-{i}");
        fs::write(
            day.join(format!("rollout-2026-11-08T09-00-00-{id}.jsonl")),
            b"{}\n",
        )
        .unwrap();
    }
    fill(&dir.0);

    assert!(set_session_account_pruning(
        &dir.0,
        &dir.0.join("missing"),
        &[],
        "s-512",
        "acct-b",
        None
    )
    .is_err());
    assert_eq!(
        session_account(&dir.0, "s-0").unwrap().as_deref(),
        Some("acct-a")
    );

    set_session_account_pruning(&dir.0, &shared_sessions, &[], "s-512", "acct-b", None).unwrap();
    assert_eq!(session_account(&dir.0, "s-0").unwrap(), None);
    assert_eq!(
        session_account(&dir.0, "s-1").unwrap().as_deref(),
        Some("acct-a")
    );
    assert_eq!(
        session_account(&dir.0, "s-512").unwrap().as_deref(),
        Some("acct-b")
    );
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);

    fs::write(day.join("rollout-2026-11-08T09-00-00-s-512.jsonl"), b"{}\n").unwrap();
    let err = set_session_account_pruning(&dir.0, &shared_sessions, &[], "s-513", "acct-b", None);
    assert!(
        err.is_err(),
        "expected full error when all exist, got {err:?}"
    );
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_forgets_no_session() {
    use super::store::lane::set_session_account_pruning;
    let dir = setup("prune-unreadable");
    let shared_sessions = dir.0.join("sessions");
    fs::create_dir_all(&shared_sessions).unwrap();
    fs::write(shared_sessions.join("notes.txt"), b"x").unwrap();
    let looping = shared_sessions.join("2026");
    std::os::unix::fs::symlink(&looping, &looping).unwrap();
    fill(&dir.0);
    let set = || {
        set_session_account_pruning(&dir.0, &shared_sessions, &[], "s-new", "acct-b", None).is_ok()
    };
    assert!(!set());
    assert_eq!(read_record(&dir.0).sessions.len(), MAX_SESSIONS);
    fs::remove_file(&looping).unwrap();
    assert!(set(), "a stray file is no reason to stop");
}
