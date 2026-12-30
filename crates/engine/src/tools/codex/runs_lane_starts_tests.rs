use super::*;
use crate::tools::codex::writer;

struct Starts {
    lanes: LanesRef,
    unpinned: Mutex<Vec<String>>,
    put_off: Mutex<Vec<String>>,
    running_when_put_off: Mutex<Vec<bool>>,
    recorded: Mutex<Vec<(bool, bool)>>,
    record_fails: AtomicBool,
    runs: OnceLock<CodexRuns>,
    shared: PathBuf,
}

impl Starts {
    fn running(&self, session: &str) -> bool {
        self.runs.get().is_some_and(|runs| runs.is_running(session))
    }
}

impl TurnLanes for Starts {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue> {
        self.lanes.acquire(session)
    }

    fn acquire_start(&self, account: &StartAccount) -> Result<TurnAccount, LaneIssue> {
        self.lanes.acquire(&account.pending_id)
    }

    fn lane_homes(&self) -> Vec<PathBuf> {
        self.lanes.lane_homes()
    }

    fn note_unpinned(&self, session: &str) {
        self.unpinned.lock().unwrap().push(session.to_string());
    }

    fn record_start(&self, session: &str, _account: &StartAccount) -> Result<(), LaneIssue> {
        let locked = writer::locked(&self.shared, session);
        let seen = (self.running(session), locked);
        self.recorded.lock().unwrap().push(seen);
        match self.record_fails.load(Ordering::SeqCst) {
            true => Err(LaneIssue::RecordFailed),
            false => Ok(()),
        }
    }

    fn history_put_off(&self, session: &str) {
        let running = self.running(session);
        self.running_when_put_off.lock().unwrap().push(running);
        self.put_off.lock().unwrap().push(session.to_string());
    }
}

struct Room {
    _dir: Dir,
    runs: CodexRuns,
    spawner: Arc<FakeSpawner>,
    sink: Arc<Collect>,
    lanes: Arc<FakeLanes>,
    starts: Arc<Starts>,
    work: PathBuf,
    lane: PathBuf,
}

fn room(tag: &str) -> Room {
    let (dir, _, spawner, sink, lanes) = setup(tag);
    let lane = dir.0.join("lane-a");
    lanes.map_private("start-1", "acct-a", lane.clone(), false);
    let starts = Arc::new(Starts {
        lanes: LanesRef(lanes.clone()),
        unpinned: Mutex::default(),
        put_off: Mutex::default(),
        running_when_put_off: Mutex::default(),
        recorded: Mutex::default(),
        record_fails: AtomicBool::new(false),
        runs: OnceLock::new(),
        shared: dir.0.join("shared"),
    });
    let runs = CodexRuns::new(
        spawner.clone(),
        dir.0.join("bin").join("codex"),
        Some("usr-bin".into()),
        sink.clone(),
    );
    runs.set_codex_home(dir.0.join("shared"));
    runs.set_lanes(starts.clone());
    let _ = starts.runs.set(runs.clone());
    Room {
        work: dir.0.clone(),
        _dir: dir,
        runs,
        spawner,
        sink,
        lanes,
        starts,
        lane,
    }
}

fn new_session(room: &Room, on: Option<&str>) -> Request {
    Request {
        session: None,
        start_account: on.map(|pending| StartAccount {
            pending_id: pending.to_string(),
            account_id: "acct-a".to_string(),
            slug: "slug-a".to_string(),
            organization: None,
            folder: room.work.to_string_lossy().into_owned(),
        }),
        ..req("", "first words", &room.work)
    }
}

fn wait_spawned(spawner: &FakeSpawner) {
    let until = Instant::now() + Duration::from_secs(10);
    while spawner.processes().is_empty() && Instant::now() < until {
        std::thread::yield_now();
    }
    assert_eq!(spawner.processes().len(), 1);
}

#[test]
fn a_quit_waits_for_a_start_codex_has_not_named() {
    for (tag, run, kills) in [
        ("quit-unnamed", FakeRun::gated(&[]), 0),
        ("quit-stubborn", FakeRun::stubborn(&[]), 1),
    ] {
        let room = room(tag);
        room.spawner.push(run);
        let (runs, request) = (room.runs.clone(), new_session(&room, Some("start-1")));
        let sending = std::thread::spawn(move || runs.send(request));
        wait_spawned(&room.spawner);

        room.runs.close_and_wait(Duration::from_secs(4));

        assert_eq!(room.lanes.log().ended, vec!["acct-a"], "{tag}");
        let process = &room.spawner.processes()[0];
        assert!(process.interrupts() > 0, "{tag}");
        assert_eq!(process.kills() > 0, kills > 0, "{tag}");
        assert!(sending.join().unwrap().is_err());
        wait_idle(&room.runs);
    }
}

#[test]
fn a_named_start_no_longer_counts_as_unnamed() {
    let room = room("quit-named");
    let started = format!(r#"{{"type":"thread.started","thread_id":"{SESSION_B}"}}"#);
    room.spawner.push(FakeRun::ok(&[&started, DONE]));
    room.runs.send(new_session(&room, Some("start-1"))).unwrap();
    wait_idle(&room.runs);
    let began = Instant::now();
    room.runs.close_and_wait(Duration::from_secs(5));
    assert!(began.elapsed() < Duration::from_secs(4));
    assert!(room.starts.unpinned.lock().unwrap().is_empty());
}

#[test]
fn a_start_without_an_account_is_noted_as_unpinned() {
    let room = room("unpinned");
    let started = format!(r#"{{"type":"thread.started","thread_id":"{SESSION_B}"}}"#);
    room.spawner.push(FakeRun::ok(&[&started, DONE]));
    room.runs.send(new_session(&room, None)).unwrap();
    wait_idle(&room.runs);
    assert_eq!(*room.starts.unpinned.lock().unwrap(), vec![SESSION_B]);
}

#[test]
fn a_history_that_could_not_come_home_is_reported() {
    let room = room("put-off");
    let started = format!(r#"{{"type":"thread.started","thread_id":"{SESSION_B}"}}"#);
    let day = room.lane.join("sessions/2026/11/08");
    let file = day.join(format!("rollout-2026-11-08T09-00-00-{SESSION_B}.jsonl"));
    room.spawner.on_spawn(Box::new(move || {
        fs::create_dir_all(&day).unwrap();
        fs::write(&file, b"first words\n").unwrap();
    }));
    let blocked = room.work.join("shared/sessions/2026/11/08");
    fs::remove_dir_all(&blocked).unwrap();
    fs::write(&blocked, b"no folder").unwrap();
    room.spawner.push(FakeRun::ok(&[&started, DONE]));
    room.runs.send(new_session(&room, Some("start-1"))).unwrap();
    let events = room.sink.wait_for(2);
    wait_idle(&room.runs);
    assert_eq!(*room.starts.put_off.lock().unwrap(), vec![SESSION_B]);
    let running = room.starts.running_when_put_off.lock().unwrap().clone();
    assert_eq!(running, vec![false], "told once it is free");
    assert!(matches!(
        &events[1],
        TurnEvent::Ended { failure: Some(why), .. } if why == "history_pending"
    ));
}

#[path = "runs_lane_failed_tests.rs"]
mod failed;
