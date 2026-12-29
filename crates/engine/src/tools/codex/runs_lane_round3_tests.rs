use super::*;
use crate::tools::codex::writer;
use std::path::PathBuf;

const NEW_THREAD: &str = "019a5c3e-lane-7bbb-8ccc-000000000099";
const SUB_THREAD: &str = "019a5c3e-lane-7bbb-8ccc-000000000088";
const REL_NEW: &str =
    "2026/11/08/rollout-2026-11-08T09-01-00-019a5c3e-lane-7bbb-8ccc-000000000099.jsonl";
const REL_SUB: &str =
    "2026/11/08/rollout-2026-11-08T09-02-00-019a5c3e-lane-7bbb-8ccc-000000000088.jsonl";

fn conflict_copies_beside(lane_home: &Path) -> Vec<PathBuf> {
    let parent = lane_home.parent().unwrap();
    let prefix = format!(
        "{}-conflict-",
        lane_home.file_name().unwrap().to_string_lossy()
    );
    let mut found: Vec<PathBuf> = fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect();
    found.sort();
    found
}

#[test]
fn late_login_cleanup_still_copies_history_back() {
    let (dir, runs, spawner, sink, lanes) = setup("late-cleanup");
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

    assert_eq!(
        events[1],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: None,
        }
    );
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nlane-grown\n");
    assert!(!lane_file.exists());
}

#[test]
fn conflict_moves_lane_copy_aside_and_next_turn_continues_without_notice() {
    let (dir, runs, spawner, sink, lanes) = setup("conflict-aside");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    let shared_file = dir.0.join("shared/sessions").join(REL_A);
    let lane_file = lane_a.join("sessions").join(REL_A);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "first", &dir.0)).unwrap();
    fs::write(&shared_file, b"base\nshared-new\n").unwrap();
    fs::write(&lane_file, b"base\nlane-new\n").unwrap();
    spawner.processes()[0].release();
    let events = sink.wait_for(2);
    wait_idle(&runs);

    assert_eq!(
        events[1],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: Some("history conflict".into()),
        }
    );
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nshared-new\n");
    assert!(!lane_file.exists());
    let moved = conflict_copies_beside(&lane_a);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(fs::read(&moved[0]).unwrap(), b"base\nlane-new\n");

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "second", &dir.0)).unwrap();
    fs::write(&lane_file, b"base\nshared-new\nturn2\n").unwrap();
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
        b"base\nshared-new\nturn2\n"
    );
    assert!(!lane_file.exists());
    assert_eq!(conflict_copies_beside(&lane_a).len(), 1);
}

#[cfg(unix)]
#[test]
fn private_turn_passes_shared_writer_lock_fd_to_child() {
    let (dir, runs, spawner, sink, lanes) = setup("keep-fd");
    let shared = dir.0.join("shared");
    fs::create_dir_all(shared.join("thread-writer-locks")).unwrap();
    lanes.map_private(SESSION_A, "acct-a", dir.0.join("lane-a"), false);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "first", &dir.0)).unwrap();
    runs.send(req(SESSION_A, "second", &dir.0)).unwrap();
    spawner.processes()[0].release();
    sink.wait_for(5);
    wait_idle(&runs);

    let specs = spawner.specs();
    assert_eq!(specs.len(), 2);
    assert!(specs[0].keep_fd.is_some(), "{:?}", specs[0]);
    assert!(specs[1].keep_fd.is_some(), "{:?}", specs[1]);
}

#[cfg(unix)]
#[test]
fn real_child_keeps_inherited_writer_lock_after_parent_drops_it() {
    use crate::tools::codex::plan::TurnSpec;
    use crate::tools::codex::process::{Next, RealSpawner};
    use std::os::fd::AsRawFd;

    let root = std::env::temp_dir().join(format!("nl-keep-fd-real-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let locks = root.join("thread-writer-locks");
    fs::create_dir_all(&locks).unwrap();
    let lock_file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join(format!("{SESSION_A}.lock")))
        .unwrap();
    lock_file.try_lock().unwrap();
    let sh = ["bin", "sh"]
        .iter()
        .fold(PathBuf::from(std::path::MAIN_SEPARATOR_STR), |p, s| {
            p.join(s)
        });
    let spec = TurnSpec {
        program: sh,
        args: vec!["-c".into(), "echo ready; exec sleep 30".into()],
        cwd: root.to_string_lossy().into_owned(),
        env: Vec::new(),
        own_group: true,
        stdin: None,
        keep_fd: Some(lock_file.as_raw_fd()),
    };
    let process = RealSpawner.spawn(&spec).unwrap();
    assert!(matches!(
        process.next(),
        Next::Line(line) if line.text == "ready"
    ));
    drop(lock_file);
    assert!(writer::locked(&root, SESSION_A));
    process.kill();
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if matches!(process.next(), Next::Exited(_)) {
            break;
        }
    }
    assert!(!writer::locked(&root, SESSION_A));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn private_turn_copies_subagent_and_new_thread_rollouts_home() {
    let (dir, runs, spawner, sink, lanes) = setup("extra-rollouts");
    let lane_a = dir.0.join("lane-a");
    let shared = dir.0.join("shared");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    let new_event =
        serde_json::json!({"type": "thread.started", "thread_id": NEW_THREAD}).to_string();

    spawner.push(FakeRun::held(&[&new_event, TURN_STARTED, DONE]));
    runs.send(req(SESSION_A, "spawn-sub", &dir.0)).unwrap();

    let new_lane = lane_a.join("sessions").join(REL_NEW);
    let sub_lane = lane_a.join("sessions").join(REL_SUB);
    fs::create_dir_all(new_lane.parent().unwrap()).unwrap();
    let new_meta = format!(
        "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{NEW_THREAD}\",\"cwd\":\"tmp\"}}}}\n"
    );
    let sub_meta = format!(
        "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{SUB_THREAD}\",\"parent_thread_id\":\"{SESSION_A}\",\"cwd\":\"tmp\"}}}}\n"
    );
    fs::write(&new_lane, &new_meta).unwrap();
    fs::write(&sub_lane, &sub_meta).unwrap();

    spawner.processes()[0].release();
    let events = sink.wait_for(2);
    wait_idle(&runs);

    assert_eq!(
        events[1],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: None,
        }
    );
    assert_eq!(
        fs::read(shared.join("sessions").join(REL_NEW)).unwrap(),
        new_meta.as_bytes()
    );
    assert_eq!(
        fs::read(shared.join("sessions").join(REL_SUB)).unwrap(),
        sub_meta.as_bytes()
    );
    assert!(!new_lane.exists());
    assert!(!sub_lane.exists());
}

#[test]
fn private_turn_completed_without_file_growth_reports_notice() {
    let (dir, runs, spawner, sink, lanes) = setup("no-growth");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a, false);

    spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    runs.send(req(SESSION_A, "silent", &dir.0)).unwrap();
    let events = sink.wait_for(2);
    wait_idle(&runs);

    assert!(
        matches!(
            &events[1],
            TurnEvent::Ended {
                session: Some(id),
                failure: Some(_),
            } if id == SESSION_A
        ),
        "expected no-growth notice, got {:?}",
        events[1]
    );
}

#[test]
fn leftover_lane_file_recovers_before_default_and_active_turns() {
    let (dir, runs, spawner, sink, lanes) = setup("recover-default-active");
    let lane_a = dir.0.join("lane-a");
    lanes.add_lane_home(lane_a.clone());
    let shared_file = dir.0.join("shared/sessions").join(REL_A);
    let lane_file = lane_a.join("sessions").join(REL_A);
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();
    fs::write(&lane_file, b"base\nfrom-lane\n").unwrap();

    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "default-turn", &dir.0)).unwrap();
    let events = sink.wait_for(2);
    wait_idle(&runs);
    assert_eq!(
        events[1],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: None
        }
    );
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nfrom-lane\n");
    assert!(!lane_file.exists());

    lanes.map_active(SESSION_A);
    fs::write(&shared_file, b"base\nfrom-lane\nshared-new\n").unwrap();
    fs::write(&lane_file, b"base\nfrom-lane\nlane-conflict\n").unwrap();
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "active-turn", &dir.0)).unwrap();
    let events = sink.wait_for(4);
    wait_idle(&runs);
    assert_eq!(
        events[3],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: Some("history conflict".into()),
        }
    );
    assert_eq!(
        fs::read(&shared_file).unwrap(),
        b"base\nfrom-lane\nshared-new\n"
    );
    assert!(!lane_file.exists());
    let moved = conflict_copies_beside(&lane_a);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(
        fs::read(&moved[0]).unwrap(),
        b"base\nfrom-lane\nlane-conflict\n"
    );

    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "active-next", &dir.0)).unwrap();
    let events = sink.wait_for(6);
    wait_idle(&runs);
    assert_eq!(
        events[5],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: None
        }
    );
}
