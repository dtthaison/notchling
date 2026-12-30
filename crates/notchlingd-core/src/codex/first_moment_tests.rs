use super::*;
use notchling_engine::tools::codex::writer::{self, WriterLock};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const LOCKS: &str = "thread-writer-locks";

fn in_folder(home: &Path, session: &str) -> Option<PathBuf> {
    find_rollout(&home.join("sessions"), session)
}

#[test]
fn the_keeper_leaves_a_session_alone_from_its_first_record() {
    let r = Rig::new("first-moment", true, false);
    fs::create_dir_all(r.codex_home.join(LOCKS)).unwrap();
    let lanes = r.codex.store_lanes().unwrap().clone();
    let (codex, data_dir) = (Arc::downgrade(&r.codex), r.data_dir.clone());
    let (codex_home, spare_home) = (r.codex_home.clone(), r.spare_home());
    let looked = AtomicBool::new(false);
    let (tell, told) = channel();
    lanes.on_away_changed(Arc::new(move || {
        let recorded = session_account(&data_dir, SESSION_1).unwrap().is_some();
        if !recorded || looked.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let locked = writer::locked(&codex_home, SESSION_1);
        let later = codex.upgrade().unwrap().bring_histories_home();
        let stayed = in_folder(&spare_home, SESSION_1).is_some();
        tell.send((locked, later, stayed)).unwrap();
    }));
    r.start_in_lane(SESSION_1);
    let seen = told.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(seen, (true, false, true), "locked, left alone, in its lane");

    let lane = in_folder(&r.spare_home(), SESSION_1).expect("still written there");
    append(
        &lane,
        &json!({"type": "event_msg", "payload": {"type": "last words"}}),
    );
    assert!(r.codex.runs().stop(SESSION_1));
    r.wait_idle();
    assert!(!lane.exists());
    let home = in_folder(&r.codex_home, SESSION_1).expect("home after its turn");
    assert!(fs::read_to_string(home).unwrap().contains("last words"));
}

#[test]
fn a_history_put_off_by_a_failed_start_comes_home_by_itself() {
    let r = Rig::new("failed-start-home", true, false);
    write_rollout_at(&r.codex_home, &r.work, SESSION_1, wall_ms());
    set_session_account(&r.data_dir, SESSION_1, SPARE_ID).unwrap();
    let lanes = r.codex.store_lanes().unwrap().clone();
    let (tell, told) = channel();
    lanes.on_away_changed(Arc::new(move || {
        let _ = tell.send(());
    }));
    r.codex.keep_histories();

    let held: Arc<Mutex<Option<WriterLock>>> = Arc::default();
    let (keep, lane_home) = (held.clone(), r.spare_home());
    r.spawner.on_spawn(Box::new(move || {
        fs::create_dir_all(lane_home.join(LOCKS)).unwrap();
        *keep.lock().unwrap() = writer::lock(&lane_home, SESSION_1).unwrap();
    }));
    r.spawner.push_error("boom");
    assert!(r.codex.start_turn(SESSION_1, "and then", None).is_err());
    assert!(in_folder(&r.spare_home(), SESSION_1).is_some(), "put off");
    assert!(held.lock().unwrap().take().is_some(), "somebody wrote it");

    let until = Instant::now() + Duration::from_secs(20);
    while in_folder(&r.spare_home(), SESSION_1).is_some() {
        let left = until.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "it never came home");
        let _ = told.recv_timeout(left);
    }
    r.codex.close();
    assert!(in_folder(&r.codex_home, SESSION_1).is_some());
}
