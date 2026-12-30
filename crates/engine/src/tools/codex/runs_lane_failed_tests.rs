use super::*;
use crate::tools::codex::writer::WriterLock;

type HeldLock = Arc<Mutex<Option<WriterLock>>>;

fn hold_lane(lane: &Path) -> Option<WriterLock> {
    fs::create_dir_all(lane.join("thread-writer-locks")).unwrap();
    writer::lock(lane, SESSION_A).unwrap()
}

fn hold_lane_at_the_next_spawn(room: &Room) -> HeldLock {
    let held = HeldLock::default();
    let (keep, lane) = (held.clone(), room.lane.clone());
    room.spawner.on_spawn(Box::new(move || {
        *keep.lock().unwrap() = hold_lane(&lane);
    }));
    held
}

fn pinned_room(tag: &str) -> Room {
    let room = room(tag);
    let lane = room.lane.clone();
    room.lanes.map_private(SESSION_A, "acct-a", lane, false);
    room
}

fn free_when_told(room: &Room, count: usize) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let told = room.starts.running_when_put_off.lock().unwrap().clone();
        if told.len() >= count {
            return told.last() == Some(&false);
        }
        assert!(Instant::now() < until, "told {} times", told.len());
        std::thread::yield_now();
    }
}

#[test]
fn a_new_session_counts_as_running_and_is_locked_before_it_is_recorded() {
    let room = room("reserved");
    fs::create_dir_all(room.starts.shared.join("thread-writer-locks")).unwrap();
    let started = format!(r#"{{"type":"thread.started","thread_id":"{SESSION_B}"}}"#);
    room.spawner.push(FakeRun::ok(&[&started, DONE]));
    room.runs.send(new_session(&room, Some("start-1"))).unwrap();
    wait_idle(&room.runs);
    let recorded = room.starts.recorded.lock().unwrap().clone();
    assert_eq!(recorded, vec![(true, true)], "running, locked");
    assert!(!room.runs.is_running(SESSION_B));
    assert!(!writer::locked(&room.starts.shared, SESSION_B));
}

#[test]
fn a_start_that_could_not_be_recorded_leaves_its_session_free() {
    let room = room("unrecorded");
    fs::create_dir_all(room.starts.shared.join("thread-writer-locks")).unwrap();
    room.starts.record_fails.store(true, Ordering::SeqCst);
    let started = format!(r#"{{"type":"thread.started","thread_id":"{SESSION_B}"}}"#);
    room.spawner.push(FakeRun::held(&[&started]));
    let got = room.runs.send(new_session(&room, Some("start-1")));
    let refused = SendError::Account(LaneIssue::RecordFailed);
    assert_eq!(got, Err(refused));
    wait_idle(&room.runs);
    let recorded = room.starts.recorded.lock().unwrap().clone();
    assert_eq!(recorded, vec![(true, true)], "running, locked");
    assert!(!room.runs.is_running(SESSION_B));
    assert!(room.runs.try_begin_move(SESSION_B).is_ok());
    assert!(!writer::locked(&room.starts.shared, SESSION_B));
    assert!(!room.runs.state().has_private());
}

#[test]
fn a_failed_start_tells_of_the_history_it_left_behind() {
    let room = pinned_room("failed-start");
    let held = hold_lane_at_the_next_spawn(&room);
    room.spawner.push_error("boom");
    let got = room.runs.send(req(SESSION_A, "hi", &room.work));
    assert!(matches!(got, Err(SendError::Spawn(_))));
    assert!(free_when_told(&room, 1), "told once it is free");
    assert!(room.lane.join("sessions").join(REL_A).is_file());

    let got = room.runs.send(req(SESSION_A, "again", &room.work));
    assert_eq!(got, Err(SendError::Account(LaneIssue::OpenElsewhere)));
    assert!(free_when_told(&room, 2), "told once it is free");
    let told = room.starts.put_off.lock().unwrap().clone();
    assert_eq!(told, vec![SESSION_A, SESSION_A]);
    drop(held);
}

#[test]
fn a_waiting_message_that_cannot_start_tells_of_the_history_it_left_behind() {
    let room = pinned_room("failed-next");
    room.spawner.push(FakeRun::held(&[TURN_STARTED]));
    room.runs.send(req(SESSION_A, "one", &room.work)).unwrap();
    room.runs.send(req(SESSION_A, "two", &room.work)).unwrap();
    let held = hold_lane_at_the_next_spawn(&room);
    room.spawner.push_error("boom");
    room.spawner.processes()[0].release();
    room.sink.wait_for(4);
    assert!(free_when_told(&room, 1), "told once it is free");
    wait_idle(&room.runs);
    drop(held);
}

#[test]
fn a_waiting_message_whose_lane_is_still_written_tells_of_it_again() {
    let room = pinned_room("locked-next");
    room.spawner.push(FakeRun::held(&[TURN_STARTED]));
    room.runs.send(req(SESSION_A, "one", &room.work)).unwrap();
    room.runs.send(req(SESSION_A, "two", &room.work)).unwrap();
    let held = hold_lane(&room.lane);
    room.spawner.processes()[0].release();
    room.sink.wait_for(4);
    assert!(free_when_told(&room, 2), "told once it is free");
    wait_idle(&room.runs);
    drop(held);
}
