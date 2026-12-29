use super::*;
use crate::tools::codex::writer;

#[test]
fn deferred_end_turn_reports_pending_and_next_turn_finishes_copy() {
    let (dir, runs, spawner, sink, lanes) = setup("deferred-copy");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    lanes.safe_to_sync.store(false, Ordering::SeqCst);
    let shared_file = dir.0.join("shared/sessions").join(REL_A);
    let lane_file = lane_a.join("sessions").join(REL_A);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "first", &dir.0)).unwrap();
    fs::write(&lane_file, b"base\nlane-grown\n").unwrap();
    spawner.processes()[0].release();
    let events = sink.wait_for(2);
    wait_idle(&runs);
    assert!(
        matches!(
            &events[1],
            TurnEvent::Ended {
                failure: Some(_),
                ..
            }
        ),
        "expected pending notice, got {:?}",
        events[1]
    );
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\n");
    assert_eq!(fs::read(&lane_file).unwrap(), b"base\nlane-grown\n");

    lanes.safe_to_sync.store(true, Ordering::SeqCst);
    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "second", &dir.0)).unwrap();
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nlane-grown\n");
    fs::write(&lane_file, b"base\nlane-grown\nturn2\n").unwrap();
    spawner.processes()[1].release();
    let events = sink.wait_for(4);
    wait_idle(&runs);
    assert_eq!(
        events[3],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: None,
        }
    );
    assert_eq!(
        fs::read(&shared_file).unwrap(),
        b"base\nlane-grown\nturn2\n"
    );
    assert!(!lane_file.exists());
}

#[test]
fn sync_back_io_error_reports_pending_instead_of_clean() {
    let (dir, runs, spawner, sink, lanes) = setup("sync-io");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    let lane_file = lane_a.join("sessions").join(REL_A);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "io", &dir.0)).unwrap();
    fs::remove_file(&lane_file).unwrap();
    fs::create_dir_all(&lane_file).unwrap();
    spawner.processes()[0].release();
    let events = sink.wait_for(2);
    wait_idle(&runs);
    assert!(
        matches!(
            &events[1],
            TurnEvent::Ended {
                failure: Some(_),
                ..
            }
        ),
        "expected io notice, got {:?}",
        events[1]
    );
}

#[test]
fn private_lane_holds_shared_writer_lock_without_creating_folder() {
    let (dir, runs, spawner, sink, lanes) = setup("writer-lock");
    let shared = dir.0.join("shared");
    let lane_a = dir.0.join("lane-a");
    let locks = shared.join("thread-writer-locks");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "no-locks-dir", &dir.0)).unwrap();
    assert!(!locks.exists());
    spawner.processes()[0].release();
    sink.wait_for(2);
    wait_idle(&runs);
    assert!(!locks.exists());

    fs::create_dir_all(&locks).unwrap();
    let held = fs::File::create(locks.join(format!("{SESSION_A}.lock"))).unwrap();
    held.try_lock().unwrap();
    assert!(matches!(
        runs.send_if_idle(req(SESSION_A, "blocked", &dir.0)),
        Err(SendError::Account(_))
    ));
    assert_eq!(spawner.specs().len(), 1);
    drop(held);

    let lane_file = lane_a.join("sessions").join(REL_A);
    let shared_file = shared.join("sessions").join(REL_A);
    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "private", &dir.0)).unwrap();
    assert!(writer::locked(&shared, SESSION_A));
    fs::write(&lane_file, b"base\nlocked\n").unwrap();
    spawner.processes()[1].release();
    sink.wait_for(4);
    wait_idle(&runs);
    assert!(!writer::locked(&shared, SESSION_A));
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nlocked\n");

    lanes.map_private(SESSION_A, "acct-a", lane_a, true);
    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "shared", &dir.0)).unwrap();
    assert!(writer::locked(&shared, SESSION_A));
    spawner.processes()[2].release();
    sink.wait_for(6);
    wait_idle(&runs);
    assert!(!writer::locked(&shared, SESSION_A));
}

#[test]
fn close_and_wait_leaves_ordinary_turns_running_without_kill() {
    let (dir, runs, spawner, sink, lanes) = setup("close-ordinary");
    lanes.map_private(SESSION_B, "acct-b", dir.0.join("lane-b"), true);
    spawner.push(FakeRun::stubborn(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "ordinary", &dir.0)).unwrap();

    let started = Instant::now();
    runs.close_and_wait(Duration::from_secs(5));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    assert_eq!(spawner.processes()[0].kills(), 0);
    assert!(runs.is_running(SESSION_A));
    spawner.processes()[0].kill();
    sink.wait_for(2);
    wait_idle(&runs);

    let (dir, runs, spawner, sink, lanes) = setup("close-mixed");
    lanes.map_private(SESSION_B, "acct-b", dir.0.join("lane-b"), true);
    spawner.push(FakeRun::stubborn(&[TURN_STARTED]));
    spawner.push(FakeRun::stubborn(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "ordinary", &dir.0)).unwrap();
    runs.send(req(SESSION_B, "private", &dir.0)).unwrap();

    runs.close_and_wait(Duration::from_millis(200));
    assert_eq!(spawner.processes()[0].interrupts(), 1);
    assert_eq!(spawner.processes()[0].kills(), 0);
    assert!(runs.is_running(SESSION_A));
    assert_eq!(spawner.processes()[1].interrupts(), 1);
    assert_eq!(spawner.processes()[1].kills(), 1);
    assert!(!runs.is_running(SESSION_B));
    assert_eq!(lanes.log().ended, vec!["acct-b"]);
    spawner.processes()[0].kill();
    sink.wait_for(4);
    wait_idle(&runs);
}

#[test]
fn still_locked_lane_home_skips_copy_back_until_released() {
    let (dir, runs, spawner, sink, lanes) = setup("lane-still-locked");
    let lane_a = dir.0.join("lane-a");
    let lane_locks = lane_a.join("thread-writer-locks");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    let shared_file = dir.0.join("shared/sessions").join(REL_A);
    let lane_file = lane_a.join("sessions").join(REL_A);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "first", &dir.0)).unwrap();
    fs::create_dir_all(&lane_locks).unwrap();
    let held = fs::File::create(lane_locks.join(format!("{SESSION_A}.lock"))).unwrap();
    held.try_lock().unwrap();
    fs::write(&lane_file, b"base\nlive-codex\n").unwrap();
    spawner.processes()[0].release();
    let events = sink.wait_for(2);
    wait_idle(&runs);
    assert!(
        matches!(
            &events[1],
            TurnEvent::Ended {
                failure: Some(_),
                ..
            }
        ),
        "expected pending notice, got {:?}",
        events[1]
    );
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\n");
    assert_eq!(fs::read(&lane_file).unwrap(), b"base\nlive-codex\n");
    assert_eq!(
        runs.send_if_idle(req(SESSION_A, "while-locked", &dir.0)),
        Err(SendError::Account(LaneIssue::OpenElsewhere))
    );

    drop(held);
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "second", &dir.0)).unwrap();
    sink.wait_for(4);
    wait_idle(&runs);
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nlive-codex\n");
    assert!(!lane_file.exists());
}

#[test]
fn limit_hit_is_not_recorded_when_turn_completes() {
    let (dir, runs, spawner, sink, lanes) = setup("limit-completed");
    lanes.map_private(SESSION_A, "acct-b", dir.0.join("lane-b"), true);
    spawner.push(FakeRun::ok(&[DONE]).stderr(LIMIT_LINE));
    runs.send(req(SESSION_A, "ok", &dir.0)).unwrap();
    sink.wait_for(2);
    wait_idle(&runs);
    assert!(lanes.log().limits.is_empty(), "{:?}", lanes.log().limits);
}
