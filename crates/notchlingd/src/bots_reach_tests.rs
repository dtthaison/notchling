use super::*;
use notchling_engine::bots::personal::reach::Member;
use std::sync::atomic::AtomicUsize;

pub(crate) struct Dir(pub(crate) PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn dir() -> Dir {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("nl-bot-reach-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("dir");
    Dir(path)
}

pub(crate) struct Maker {
    pub(crate) homes: Mutex<Vec<PathBuf>>,
    pub(crate) souls: Mutex<Vec<String>>,
}

struct Script(VecDeque<BrainEvent>);

impl BrainRun for Script {
    fn next(&mut self) -> Option<BrainEvent> {
        self.0.pop_front()
    }
}

impl Spawner for Maker {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        lock(&self.homes).push(req.home.to_path_buf());
        if let Ok(soul) = std::fs::read_to_string(req.home.join("SOUL.md")) {
            lock(&self.souls).push(soul);
        }
        std::fs::write(
            req.home.join("work").join("out").join("note.txt"),
            b"made there",
        )
        .map_err(|e| e.to_string())?;
        Ok(Box::new(Script(VecDeque::from(vec![
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            BrainEvent::Text(format!("ran: {}", req.prompt)),
            BrainEvent::Done,
        ]))))
    }
}

pub(crate) fn maker() -> Arc<Maker> {
    Arc::new(Maker {
        homes: Mutex::new(Vec::new()),
        souls: Mutex::new(Vec::new()),
    })
}

pub(crate) struct LinkFleet {
    pub(crate) member: MemberRuns,
    pub(crate) calls: AtomicUsize,
    pub(crate) down: std::sync::atomic::AtomicBool,
}

impl Fleet for LinkFleet {
    fn status(&self) -> Value {
        json!({"me": "mac", "members": [
            {"id": "mac", "online": true, "state": "active"},
            {"id": "m1", "online": !self.down.load(Ordering::SeqCst), "state": "active"}]})
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if node != "m1" || self.down.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::Unavailable, "down"));
        }
        self.member.call(op, &args)
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

pub(crate) fn link(root: &Path, brain: Arc<Maker>) -> Arc<LinkFleet> {
    let brain: Arc<dyn Spawner> = brain;
    Arc::new(LinkFleet {
        member: MemberRuns::new(root.join("member"), Arc::new(move || Some(brain.clone()))),
        calls: AtomicUsize::new(0),
        down: std::sync::atomic::AtomicBool::new(false),
    })
}

fn why(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}

fn drain(run: &mut dyn BrainRun) -> Vec<BrainEvent> {
    let mut events = Vec::new();
    while let Some(event) = run.next() {
        events.push(event);
    }
    events
}

#[test]
fn members_come_from_the_cluster_status_with_their_marks() {
    let status = json!({"me": "mac", "members": [
        {"id": "mac", "online": true, "state": "active"},
        {"id": "m1", "online": true, "state": "active"},
        {"id": "m2", "online": true, "state": "pending"}]});
    let members = members_of(&status, &["m1".to_string()]);
    assert_eq!(
        members,
        vec![
            Member {
                id: "mac".into(),
                online: true,
                home: true,
                marked: false
            },
            Member {
                id: "m1".into(),
                online: true,
                home: false,
                marked: true
            },
            Member {
                id: "m2".into(),
                online: false,
                home: false,
                marked: false
            },
        ]
    );
}

#[test]
fn a_run_on_a_member_streams_its_events_home_and_its_files_wait_for_the_ack() {
    let d = dir();
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    std::fs::write(home.root().join("SOUL.md"), "# Soul").expect("soul");
    let brain = maker();
    let fleet = link(&d.0, brain.clone());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data.clone())
        .with_poll(Duration::from_millis(5));
    let mut run = spawner
        .start(&TurnRequest {
            bot: "assistant",
            home: home.root(),
            prompt: "hello",
            resume: None,
            config_hash: "h",
            pick: None,
            owner: true,
        })
        .expect("start");
    let events = drain(run.as_mut());
    assert_eq!(
        events,
        vec![
            BrainEvent::Accepted {
                session: Some("s1".into())
            },
            BrainEvent::Text("ran: hello".into()),
            BrainEvent::Done,
        ]
    );
    let staged = lock(&brain.homes)[0].clone();
    assert!(!staged.starts_with(&data));
    assert!(!staged.exists(), "the member drops its staged home");
    let outbox = fleet
        .member
        .call(NODE_BOT_OUTBOX, &json!({"run": "personal.assistant"}))
        .expect("outbox");
    assert_eq!(outbox["files"][0]["name"], "note.txt");
    let coming = Homecoming {
        reach: Arc::new(FleetReach(fleet.clone(), data.clone())),
        data: data.clone(),
        node: "m1".into(),
    };
    let ids = coming.bring(&home, "t1", 5).expect("home");
    assert_eq!(ids.len(), 1);
    let store = MediaStore::for_bot(&data, &home, None);
    let item = store.get(&ids[0]).expect("item");
    assert_eq!(store.read(&item.id).expect("bytes"), b"made there");
    assert_eq!(item.provenance.run.as_deref(), Some("t1"));
    let after = fleet
        .member
        .call(NODE_BOT_OUTBOX, &json!({"run": "personal.assistant"}))
        .expect("outbox");
    assert_eq!(
        after["files"],
        json!([]),
        "a member keeps no media after the ack"
    );
}

#[test]
fn a_member_that_drops_off_mid_run_ends_the_turn_as_lost() {
    let d = dir();
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    let fleet = link(&d.0, maker());
    let spawner =
        NodeSpawner::new(fleet.clone(), "m1", "personal", data).with_poll(Duration::from_millis(1));
    let mut run = spawner
        .start(&TurnRequest {
            bot: "assistant",
            home: home.root(),
            prompt: "x",
            resume: None,
            config_hash: "h",
            pick: None,
            owner: false,
        })
        .expect("start");
    fleet.down.store(true, Ordering::SeqCst);
    assert_eq!(drain(run.as_mut()), vec![BrainEvent::Lost]);
}

#[test]
fn a_member_refuses_paths_outside_the_staged_home_and_bad_runs() {
    let d = dir();
    let member = MemberRuns::new(d.0.clone(), Arc::new(|| None));
    let e = member
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x"}),
        )
        .expect_err("no brain");
    assert_eq!(why(&e), Some("no_brain"));
    let brain: Arc<dyn Spawner> = maker();
    let member = MemberRuns::new(d.0.clone(), Arc::new(move || Some(brain.clone())));
    let e = member
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x",
                "files": [{"path": "../escape", "data": "eA=="}]}),
        )
        .expect_err("escape");
    assert_eq!(why(&e), Some("bad_path"));
    assert!(!d.0.join("escape").exists());
    let e = member
        .call(
            NODE_BOT_FILE,
            &json!({"run": "../x", "sha": "a", "from": 0}),
        )
        .expect_err("run");
    assert_eq!(why(&e), Some("bad_run"));
}

pub(crate) struct FleetReach(pub(crate) Arc<LinkFleet>, pub(crate) PathBuf);

impl Reach for FleetReach {
    fn members(&self, _: &str) -> Vec<Member> {
        members_of(&self.0.status(), &["m1".to_string()])
    }

    fn spawner(&self, organization: &str, node: &str) -> Arc<dyn Spawner> {
        Arc::new(
            NodeSpawner::new(self.0.clone(), node, organization, self.1.clone())
                .with_poll(Duration::from_millis(5)),
        )
    }

    fn outbox(&self, node: &str, run: &str) -> Result<Vec<Kept>, &'static str> {
        outbox_via(self.0.as_ref(), node, run)
    }

    fn chunk(&self, node: &str, run: &str, sha: &str, from: u64) -> Result<Vec<u8>, &'static str> {
        chunk_via(self.0.as_ref(), node, run, sha, from)
    }

    fn ack(&self, node: &str, run: &str, sha: &str) {
        let _ = self
            .0
            .call(node, NODE_BOT_ACK, json!({"run": run, "sha": sha}));
    }
}
