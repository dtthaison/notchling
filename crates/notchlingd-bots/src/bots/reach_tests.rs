use super::*;
use notchling_work::bots::personal::reach::{Member, MAX_FILES};
use std::collections::HashSet;
use std::sync::atomic::AtomicUsize;

pub(crate) struct Dir(pub PathBuf);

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
    pub(crate) skills: Mutex<Vec<String>>,
    pub(crate) picks: Mutex<Vec<String>>,
}

pub(super) struct Script(pub(super) VecDeque<BrainEvent>);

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
        if let Ok(skill) = std::fs::read_to_string(req.home.join("skills/foo/SKILL.md")) {
            lock(&self.skills).push(skill);
        }
        if let Some(pick) = req.pick {
            lock(&self.picks).push(pick.account.clone());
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
        skills: Mutex::new(Vec::new()),
        picks: Mutex::new(Vec::new()),
    })
}

pub(crate) struct LinkFleet {
    pub(crate) member: MemberRuns,
    pub(crate) calls: AtomicUsize,
    pub(crate) down: std::sync::atomic::AtomicBool,
    pub(crate) fail: Mutex<HashSet<String>>,
}

pub(crate) struct Open;

impl MemberGate for Open {
    fn check(&self, organization: &str, caller: &str) -> Result<(), &'static str> {
        if caller != "mac" {
            return Err("not_member");
        }
        if organization != "personal" {
            return Err("not_member");
        }
        Ok(())
    }
}

pub(crate) fn open_gate() -> GateSlot {
    let gate: Arc<dyn MemberGate> = Arc::new(Open);
    Arc::new(move || Some(gate.clone()))
}

pub(crate) fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(secs))
        .expect("finished before the deadline")
}

impl Fleet for LinkFleet {
    fn status(&self) -> Value {
        json!({"me": "mac", "members": [
            {"id": "mac", "online": true, "state": "active"},
            {"id": "m1", "online": !self.down.load(Ordering::SeqCst), "state": "active"}]})
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if node != "m1" || self.down.load(Ordering::SeqCst) || lock(&self.fail).contains(op) {
            return Err(ApiError::new(ErrorCode::Unavailable, "down"));
        }
        self.member.call(op, &args, "mac")
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

pub(crate) fn link(root: &Path, brain: Arc<Maker>) -> Arc<LinkFleet> {
    link_with(root, brain)
}

pub(crate) fn link_with(root: &Path, brain: Arc<dyn Spawner>) -> Arc<LinkFleet> {
    link_gated(root, brain, open_gate())
}

pub(crate) struct Refuse(pub(crate) &'static str);

impl MemberGate for Refuse {
    fn check(&self, _: &str, _: &str) -> Result<(), &'static str> {
        Err(self.0)
    }
}

pub(crate) fn refusing(reason: &'static str) -> GateSlot {
    let gate: Arc<dyn MemberGate> = Arc::new(Refuse(reason));
    Arc::new(move || Some(gate.clone()))
}

pub(crate) fn link_gated(root: &Path, brain: Arc<dyn Spawner>, gate: GateSlot) -> Arc<LinkFleet> {
    Arc::new(LinkFleet {
        member: MemberRuns::new(
            root.join("member"),
            Arc::new(move || Some(brain.clone())),
            gate,
        ),
        calls: AtomicUsize::new(0),
        down: std::sync::atomic::AtomicBool::new(false),
        fail: Mutex::new(HashSet::new()),
    })
}

pub(crate) fn why(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}

fn drain(mut run: Box<dyn BrainRun>) -> Vec<BrainEvent> {
    let mut events = Vec::new();
    while let Some(event) = run.next() {
        events.push(event);
    }
    events
}

fn ran(spawner: NodeSpawner, home: &BotHome, pick: Option<Choice>) -> Vec<BrainEvent> {
    let home = home.clone();
    within(20, move || {
        let run = spawner
            .start(&TurnRequest {
                bot: "assistant",
                home: home.root(),
                prompt: "hello",
                resume: None,
                config_hash: "h",
                pick: pick.as_ref(),
                owner: true,
                guard: Default::default(),
            })
            .expect("start");
        drain(run)
    })
}

pub(crate) fn whose() -> Value {
    json!({"organization": "personal", "bot": "assistant"})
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
    let events = ran(spawner, &home, None);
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
        .call(NODE_BOT_OUTBOX, &whose(), "mac")
        .expect("outbox");
    assert_eq!(outbox["files"][0]["name"], "note.txt");
    let coming = coming(&fleet, &data);
    let ids = coming.bring(&home, "t1", 5).expect("home").ids;
    assert_eq!(ids.len(), 1);
    let store = MediaStore::for_bot(&data, &home, None);
    let item = store.get(&ids[0]).expect("item");
    assert_eq!(store.read(&item.id).expect("bytes"), b"made there");
    assert_eq!(item.provenance.run.as_deref(), Some("t1"));
    let after = fleet
        .member
        .call(NODE_BOT_OUTBOX, &whose(), "mac")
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
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data)
        .with_poll(Duration::from_millis(1))
        .with_limit(Duration::from_secs(10));
    let run = spawner
        .start(&TurnRequest {
            bot: "assistant",
            home: home.root(),
            prompt: "x",
            resume: None,
            config_hash: "h",
            pick: None,
            owner: false,
            guard: Default::default(),
        })
        .expect("start");
    fleet.down.store(true, Ordering::SeqCst);
    assert_eq!(drain(run), vec![BrainEvent::Lost]);
}

#[test]
fn a_member_refuses_paths_outside_the_staged_home_and_bad_runs() {
    let d = dir();
    let member = MemberRuns::new(d.0.clone(), Arc::new(|| None), open_gate());
    let e = member
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x"}),
            "mac",
        )
        .expect_err("no brain");
    assert_eq!(why(&e), Some("no_brain"));
    let brain: Arc<dyn Spawner> = maker();
    let member = MemberRuns::new(
        d.0.clone(),
        Arc::new(move || Some(brain.clone())),
        open_gate(),
    );
    let e = member
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x",
                "files": [{"path": "../escape", "data": "eA=="}]}),
            "mac",
        )
        .expect_err("escape");
    assert_eq!(why(&e), Some("bad_path"));
    assert!(!d.0.join("escape").exists());
    let e = member
        .call(
            NODE_BOT_FILE,
            &json!({"organization": "../x", "bot": "a", "sha": "a", "from": 0}),
            "mac",
        )
        .expect_err("run");
    assert_eq!(why(&e), Some("bad_bot"));
}

pub(crate) struct FleetReach(pub(crate) Arc<LinkFleet>, pub(crate) PathBuf);

impl Reach for FleetReach {
    fn members(&self, _: &str) -> Vec<Member> {
        members_of(&self.0.status(), &["m1".to_string()])
    }

    fn spawner(&self, organization: &str, node: &str, limit: Duration) -> Arc<dyn Spawner> {
        Arc::new(
            NodeSpawner::new(self.0.clone(), node, organization, self.1.clone())
                .with_poll(Duration::from_millis(5))
                .with_limit(limit),
        )
    }

    fn fleet(&self) -> Arc<dyn Fleet> {
        self.0.clone()
    }
}

pub(crate) fn coming(fleet: &Arc<LinkFleet>, data: &Path) -> Homecoming {
    Homecoming {
        fleet: fleet.clone(),
        data: data.to_path_buf(),
        node: "m1".into(),
        within: Duration::from_secs(10),
        max_gb: None,
    }
}

pub(crate) struct Slow {
    pub(crate) started: AtomicBool,
    pub(crate) stopped: Arc<AtomicBool>,
}

struct SlowRun(Arc<AtomicBool>);

impl BrainRun for SlowRun {
    fn next(&mut self) -> Option<BrainEvent> {
        let until = Instant::now() + Duration::from_secs(30);
        while !self.0.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        Some(BrainEvent::Failed {
            reason: "stopped".into(),
        })
    }
}

impl Spawner for Slow {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        std::fs::write(req.home.join("work").join("out").join("late.txt"), b"late")
            .map_err(|e| e.to_string())?;
        self.started.store(true, Ordering::SeqCst);
        Ok(Box::new(SlowRun(self.stopped.clone())))
    }

    fn stop(&self, _: &Path) -> bool {
        self.stopped.store(true, Ordering::SeqCst);
        true
    }
}

pub(crate) fn slow() -> Arc<Slow> {
    Arc::new(Slow {
        started: AtomicBool::new(false),
        stopped: Arc::new(AtomicBool::new(false)),
    })
}

pub(super) struct Crash;

struct CrashRun;

impl BrainRun for CrashRun {
    fn next(&mut self) -> Option<BrainEvent> {
        panic!("brain fell over")
    }
}

impl Spawner for Crash {
    fn start(&self, _: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        Ok(Box::new(CrashRun))
    }
}

fn turn<'a>(home: &'a BotHome, pick: Option<&'a Choice>) -> TurnRequest<'a> {
    TurnRequest {
        bot: "assistant",
        home: home.root(),
        prompt: "hi",
        resume: None,
        config_hash: "h",
        pick,
        owner: true,
        guard: Default::default(),
    }
}

fn laid(d: &Dir) -> (PathBuf, BotHome) {
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    (data, home)
}

fn homes_left(d: &Dir) -> usize {
    std::fs::read_dir(d.0.join("member").join("homes"))
        .map(|r| r.count())
        .unwrap_or(0)
}

#[test]
fn a_bot_with_a_skill_folder_runs_on_a_member() {
    let d = dir();
    let (data, home) = laid(&d);
    std::fs::create_dir_all(home.root().join("skills/foo")).expect("skill dir");
    std::fs::write(home.root().join("skills/foo/SKILL.md"), "# Foo").expect("skill");
    let brain = maker();
    let fleet = link(&d.0, brain.clone());
    let spawner =
        NodeSpawner::new(fleet.clone(), "m1", "personal", data).with_poll(Duration::from_millis(5));
    assert_eq!(ran(spawner, &home, None).last(), Some(&BrainEvent::Done));
    assert_eq!(*lock(&brain.skills), vec!["# Foo".to_string()]);
}

#[test]
#[cfg(unix)]
fn a_symlink_in_a_pinned_folder_is_refused_before_sending() {
    let d = dir();
    let (data, home) = laid(&d);
    std::fs::create_dir_all(home.root().join("skills")).expect("skills");
    std::os::unix::fs::symlink("/etc/hosts", home.root().join("skills/hosts")).expect("link");
    let fleet = link(&d.0, maker());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data);
    let e = spawner.start(&turn(&home, None)).err();
    assert_eq!(e.as_deref(), Some("symlink"));
    assert_eq!(fleet.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_member_refuses_a_staged_home_over_the_cap_and_leaves_no_home() {
    let d = dir();
    let fleet = link(&d.0, maker());
    let half = to_base64(&vec![b'a'; (MAX_STAGED_BYTES / 2 + 1) as usize]);
    let e = fleet
        .member
        .call(
            NODE_BOT_START,
            &json!({"organization": "personal", "bot": "assistant", "prompt": "x",
                "files": [{"path": "skills/a/", "data": ""},
                    {"path": "skills/a/one", "data": half},
                    {"path": "skills/a/two", "data": half}]}),
            "mac",
        )
        .expect_err("too big");
    assert_eq!(why(&e), Some("too_big"));
    assert_eq!(homes_left(&d), 0);
}

#[test]
fn outputs_are_stored_under_the_media_lock() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link(&d.0, maker());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data.clone())
        .with_poll(Duration::from_millis(5));
    ran(spawner, &home, None);
    let (tx, rx) = std::sync::mpsc::channel();
    let early = with_media_lock(|| {
        let coming = coming(&fleet, &data);
        let home = home.clone();
        std::thread::spawn(move || {
            let _ = tx.send(coming.bring(&home, "t1", 5));
        });
        rx.recv_timeout(Duration::from_millis(300)).is_ok()
    });
    assert!(!early, "the store waits for the media lock");
    let brought = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("brought after the lock")
        .expect("brought");
    assert_eq!(brought.ids.len(), 1);
}

#[test]
fn a_file_the_mac_refuses_is_dropped_on_the_member_and_noted() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link(&d.0, maker());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data.clone())
        .with_poll(Duration::from_millis(5));
    ran(spawner, &home, None);
    let outbox = Outbox::new(d.0.join("member").join("outbox"));
    let run = bucket("personal", "assistant");
    let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
    elf.resize(256, 0);
    outbox.keep(&run, "tool", &elf, now_ms()).expect("keep");
    outbox.keep(&run, "old.txt", b"old", 0).expect("keep old");
    let brought = coming(&fleet, &data)
        .bring(&home, "t1", 5)
        .expect("brought");
    assert_eq!((brought.ids.len(), brought.failed), (1, 1));
    let left = fleet
        .member
        .call(NODE_BOT_OUTBOX, &whose(), "mac")
        .expect("outbox");
    assert_eq!(left["files"], json!([]), "{left}");
    assert_eq!(left["dropped"], json!([]), "{left}");
    let notes = load_notes(&notes_path(&data, "personal", "assistant"));
    assert_eq!(notes.failed[0].name, "tool");
    assert_eq!(notes.failed[0].reason, "refused");
    assert_eq!(notes.dropped[0].name, "old.txt");
    assert_eq!(notes.owed, None);
    let again = coming(&fleet, &data)
        .bring(&home, "t2", 6)
        .expect("brought again");
    assert_eq!((again.ids.len(), again.failed), (0, 0));
}

#[test]
fn a_file_that_does_not_fit_stays_owed_and_new_files_pass_it() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link(&d.0, maker());
    let outbox = Outbox::new(d.0.join("member").join("outbox"));
    let run = bucket("personal", "assistant");
    outbox
        .keep(&run, "big.txt", b"too much", now_ms())
        .expect("keep");
    let full = Homecoming {
        max_gb: Some(0),
        ..coming(&fleet, &data)
    };
    let brought = full.bring(&home, "t1", 5).expect("brought");
    assert_eq!((brought.ids.len(), brought.failed), (0, 1));
    let notes = load_notes(&notes_path(&data, "personal", "assistant"));
    assert_eq!(notes.failed[0].reason, "full");
    assert_eq!(notes.owed.as_deref(), Some("m1"));
    assert_eq!(notes.due(5), Some("m1"));
    full.bring(&home, "t2", 6).expect("brought again");
    let notes = load_notes(&notes_path(&data, "personal", "assistant"));
    assert_eq!(notes.tries, 2);
    assert_eq!(notes.due(7), None, "the sweep backs off");
    outbox
        .keep(&run, "new.txt", b"new", now_ms() + 1)
        .expect("keep new");
    let left = fleet
        .member
        .call(NODE_BOT_OUTBOX, &whose(), "mac")
        .expect("outbox");
    assert_eq!(left["files"][0]["name"], "new.txt", "{left}");
    assert_eq!(left["files"][1]["name"], "big.txt", "{left}");
    let brought = coming(&fleet, &data).bring(&home, "t3", 8).expect("home");
    assert_eq!(brought.ids.len(), 2);
    let notes = load_notes(&notes_path(&data, "personal", "assistant"));
    assert_eq!((notes.owed, notes.tries), (None, 0));
}

#[test]
fn a_remote_run_past_its_limit_is_lost_and_stopped_on_the_member() {
    let d = dir();
    let (data, home) = laid(&d);
    let brain = slow();
    let fleet = link_with(&d.0, brain.clone());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data)
        .with_poll(Duration::from_millis(5))
        .with_limit(Duration::from_millis(100));
    assert_eq!(ran(spawner, &home, None), vec![BrainEvent::Lost]);
    assert!(brain.stopped.load(Ordering::SeqCst));
}

#[test]
fn a_member_job_that_panics_reports_a_failure() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link_with(&d.0, Arc::new(Crash));
    let spawner =
        NodeSpawner::new(fleet.clone(), "m1", "personal", data).with_poll(Duration::from_millis(5));
    let read = BrainEvent::Marks(RunMarks::OUTSIDE);
    let failed = BrainEvent::Failed {
        reason: "crashed".into(),
    };
    assert_eq!(ran(spawner, &home, None), [read, failed]);
    assert_eq!(homes_left(&d), 0);
}

#[test]
fn a_member_checks_its_switch_and_organization_itself_but_not_marks() {
    let status = json!({"me": "m1", "members": [{"id": "m1"}, {"id": "mac"}]});
    assert_eq!(member_allows(false, &status, "mac"), Err("bots_off"));
    assert_eq!(member_allows(true, &status, "far"), Err("not_member"));
    let elsewhere = json!({"me": "m1", "members": [{"id": "mac"}]});
    assert_eq!(member_allows(true, &elsewhere, "mac"), Err("not_member"));
    assert_eq!(member_allows(true, &status, "mac"), Ok(()));
    let d = dir();
    let fleet = link(&d.0, maker());
    let e = fleet
        .member
        .call(
            NODE_BOT_START,
            &json!({"organization": "work", "bot": "assistant", "prompt": "x"}),
            "mac",
        )
        .expect_err("other org");
    assert_eq!(why(&e), Some("not_member"));
    let e = fleet
        .member
        .call(NODE_BOT_OUTBOX, &whose(), "far")
        .expect_err("other caller");
    assert_eq!(why(&e), Some("not_member"));
    let shut = MemberRuns::new(d.0.join("shut"), Arc::new(|| None), Arc::new(|| None));
    let e = shut
        .call(NODE_BOT_OUTBOX, &whose(), "mac")
        .expect_err("no gate");
    assert_eq!(why(&e), Some("no_machine"));
}

pub(crate) fn gate_over(
    d: &Dir,
    machines: &[notchling_engine::machines::registry::Machine],
) -> (ClusterGate, Arc<SwitchFlag>) {
    let registry = RegistryFiles::single(&d.0.join("registry"));
    if !machines.is_empty() {
        assert!(registry.save(machines));
    }
    let status = json!({"me": "m1", "members": [
        {"id": "m1", "name": "worker"}, {"id": "mac", "name": "Mac"}]});
    let switch = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let gate = ClusterGate {
        cluster: Arc::new(move || status.clone()),
        registry,
        switch: Arc::downgrade(&switch),
    };
    (gate, switch)
}

#[test]
fn a_member_with_no_machines_trusts_its_own_cluster_for_membership() {
    let d = dir();
    let (gate, switch) = gate_over(&d, &[]);
    assert_eq!(gate.check("personal", "mac"), Ok(()));
    assert_eq!(gate.check("personal", "far"), Err("not_member"));
    assert_eq!(gate.check("work", "mac"), Err("not_member"));
    switch.set(false);
    assert_eq!(gate.check("personal", "mac"), Err("bots_off"));
}

#[test]
fn a_member_that_knows_only_the_mac_puts_the_whole_cluster_in_its_organization() {
    let d = dir();
    let mut mac = notchling_engine::machines::registry::Machine::new("Mac", "mac.local", "me");
    mac.organization = Some("work".into());
    let (gate, _switch) = gate_over(&d, &[mac]);
    assert_eq!(gate.check("work", "mac"), Ok(()));
    assert_eq!(gate.check("work", "far"), Err("not_member"));
    assert_eq!(gate.check("personal", "mac"), Err("not_member"));
}

#[test]
fn a_split_registry_names_each_member_and_leaves_the_rest_out() {
    let split = json!({"me": "m1", "members": [
        {"id": "m1", "name": "a"}, {"id": "mac", "name": "b"}, {"id": "m2", "name": "c"}]});
    let mut a = notchling_engine::machines::registry::Machine::new("a", "a", "me");
    a.organization = Some("one".into());
    let mut b = notchling_engine::machines::registry::Machine::new("b", "b", "me");
    b.organization = Some("two".into());
    for unmatched in [Unmatched::Inferred, Unmatched::Excluded] {
        let status = organized(split.clone(), &[a.clone(), b.clone()], unmatched);
        assert_eq!(status["members"][0]["organization"], "one");
        assert_eq!(status["members"][1]["organization"], "two");
        assert_eq!(status["members"][2]["organization"], Value::Null);
    }
}

#[test]
fn the_home_side_places_nothing_on_members_the_registry_does_not_name() {
    let raw = json!({"me": "mac", "members": [
        {"id": "mac", "name": "Mac", "online": true, "state": "active"},
        {"id": "m1", "name": "worker", "online": true, "state": "active"}]});
    let status = organized(raw.clone(), &[], Unmatched::Excluded);
    assert!(status["members"]
        .as_array()
        .expect("members")
        .iter()
        .all(|m| m["organization"].is_null()));
    let personal = of_organization(status, "personal");
    assert_eq!(personal["members"], json!([]));
    assert!(members_of(&personal, &["m1".to_string()]).is_empty());
    let inferred = of_organization(organized(raw, &[], Unmatched::Inferred), "personal");
    assert_eq!(inferred["members"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_job_id_names_the_node_that_asked() {
    let one = new_job_id("0123456789abcdef");
    let two = new_job_id("fedcba9876543210");
    assert!(one.starts_with("r0123456789abcdef-"), "{one}");
    assert!(two.starts_with("rfedcba9876543210-"), "{two}");
    let long = new_job_id(&format!("{}../\u{202e}{}", "a".repeat(40), u64::MAX));
    assert!(long.starts_with(&format!("r{}-", "a".repeat(16))), "{long}");
    for id in [one, two, long, new_job_id("")] {
        assert!(valid_job(&id), "{id}");
        assert!(id.len() <= 64, "{id}");
    }
}

#[test]
fn a_job_is_read_only_by_its_caller_and_goes_after_the_ack() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link(&d.0, maker());
    let spawner = NodeSpawner::new(fleet.clone(), "m1", "personal", data.clone())
        .with_poll(Duration::from_millis(5));
    ran(spawner, &home, None);
    assert_eq!(fleet.member.jobs(), 1);
    let job = lock(&fleet.member.jobs)
        .keys()
        .next()
        .cloned()
        .expect("job");
    let e = fleet
        .member
        .call(NODE_BOT_STATUS, &json!({"job": job}), "far")
        .expect_err("not the caller's");
    assert_eq!(why(&e), Some("no_job"));
    coming(&fleet, &data)
        .bring(&home, "t1", 5)
        .expect("brought");
    assert_eq!(fleet.member.jobs(), 0);
}

#[test]
fn a_member_sweeps_stale_homes_when_it_starts() {
    let d = dir();
    std::fs::create_dir_all(d.0.join("member").join("homes").join("b1-0")).expect("stale");
    let _fleet = link(&d.0, maker());
    assert_eq!(homes_left(&d), 0);
}

#[test]
fn the_pick_sent_to_a_member_names_no_mac_account() {
    let d = dir();
    let (data, home) = laid(&d);
    let brain = maker();
    let fleet = link(&d.0, brain.clone());
    let spawner =
        NodeSpawner::new(fleet.clone(), "m1", "personal", data).with_poll(Duration::from_millis(5));
    let pick = Choice {
        tool: "claude".into(),
        account: "work-login".into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    };
    ran(spawner, &home, Some(pick));
    assert_eq!(*lock(&brain.picks), vec![ACTIVE_ACCOUNT.to_string()]);
}

struct Many;

impl Fleet for Many {
    fn status(&self) -> Value {
        json!({})
    }

    fn call(&self, _: &str, _: &str, _: Value) -> Result<Value, ApiError> {
        let one = json!({"name": "a", "sha256": "0".repeat(64), "size": 1, "keptMs": 0});
        Ok(json!({"files": vec![one; MAX_FILES + 1]}))
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

#[test]
fn the_mac_takes_at_most_64_files_from_a_member() {
    assert_eq!(
        outbox_via(&Many, "m1", ("personal", "assistant")),
        Err("too_many")
    );
}

pub(crate) fn fail(fleet: &LinkFleet, op: &str) {
    lock(&fleet.fail).insert(op.to_string());
}

pub(crate) fn heal(fleet: &LinkFleet) {
    lock(&fleet.fail).clear();
}

struct Odd;

impl Fleet for Odd {
    fn status(&self) -> Value {
        json!({})
    }

    fn call(&self, _: &str, _: &str, _: Value) -> Result<Value, ApiError> {
        let file = json!({"name": "a\u{202e}txt.exe\u{7}", "sha256": "0".repeat(64),
            "size": 1, "keptMs": 0});
        Ok(
            json!({"files": [file], "dropped": ["ok.txt", "evil\u{202e}gpj.exe",
            "zero\u{200b}width", "bell\u{7}", "tag\u{e0041}"]}),
        )
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

struct Counted(Arc<LinkFleet>, Mutex<Vec<String>>);

impl Fleet for Counted {
    fn status(&self) -> Value {
        self.0.status()
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        if op == NODE_BOT_FILE {
            lock(&self.1).push(args["sha"].as_str().unwrap_or_default().to_string());
        }
        self.0.call(node, op, args)
    }

    fn push(&self, node: &str, transfer: &str, file: &Path) -> Result<(), ApiError> {
        self.0.push(node, transfer, file)
    }
}

#[test]
fn a_full_store_stops_fetching_the_files_after_it() {
    let d = dir();
    let (data, home) = laid(&d);
    let fleet = link(&d.0, maker());
    let outbox = Outbox::new(d.0.join("member").join("outbox"));
    let run = bucket("personal", "assistant");
    for (name, body) in [
        ("a.txt", b"first".as_slice()),
        ("b.txt", b"second"),
        ("c.txt", b"third"),
    ] {
        outbox.keep(&run, name, body, now_ms()).expect("keep");
    }
    let counted = Arc::new(Counted(fleet.clone(), Mutex::new(Vec::new())));
    let full = Homecoming {
        fleet: counted.clone(),
        max_gb: Some(0),
        ..coming(&fleet, &data)
    };
    let brought = within(30, move || full.bring(&home, "t1", 5)).expect("brought");
    assert!(brought.left);
    assert_eq!((brought.ids.len(), brought.failed), (0, 1));
    let fetched: HashSet<String> = lock(&counted.1).iter().cloned().collect();
    assert_eq!(fetched.len(), 1, "{fetched:?}");
    assert_eq!(outbox.list(&run).len(), 3);
}

#[test]
fn names_from_a_member_carry_no_hidden_characters() {
    let listed = outbox_via(&Odd, "m1", ("personal", "assistant")).expect("listed");
    assert_eq!(listed.dropped, vec!["ok.txt".to_string()]);
    assert_eq!(listed.files[0].name, "a_txt.exe_");
}

struct LateStart(Arc<LinkFleet>);

impl Fleet for LateStart {
    fn status(&self) -> Value {
        self.0.status()
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        let answer = self.0.call(node, op, args);
        if op == NODE_BOT_START {
            return Err(ApiError::new(
                ErrorCode::Failed,
                "the cluster node didn't answer",
            ));
        }
        answer
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

#[test]
fn a_start_the_mac_gave_up_on_is_stopped_on_the_member() {
    let d = dir();
    let (data, home) = laid(&d);
    let brain = slow();
    let link = link_with(&d.0, brain.clone());
    let spawner = NodeSpawner::new(Arc::new(LateStart(link.clone())), "m1", "personal", data)
        .with_poll(Duration::from_millis(5));
    let e = spawner.start(&turn(&home, None)).err();
    assert_eq!(e.as_deref(), Some("unreachable"));
    let job = lock(&link.member.jobs).keys().next().cloned().expect("job");
    within(10, {
        let link = link.clone();
        move || loop {
            let status = link
                .member
                .call(NODE_BOT_STATUS, &json!({"job": job, "from": 0}), "mac")
                .expect("status");
            if status["done"] == json!(true) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    assert!(
        !brain.started.load(Ordering::SeqCst) || brain.stopped.load(Ordering::SeqCst),
        "the turn did not run on"
    );
}

#[test]
fn a_stop_that_comes_before_its_start_keeps_the_turn_from_running() {
    let d = dir();
    let brain = maker();
    let fleet = link(&d.0, brain.clone());
    let e = fleet
        .member
        .call(NODE_BOT_STOP, &json!({"job": "r1-2-3"}), "mac")
        .expect_err("no job yet");
    assert_eq!(why(&e), Some("no_job"));
    let mut args = whose();
    args["prompt"] = json!("x");
    args["job"] = json!("r1-2-3");
    let e = fleet
        .member
        .call(NODE_BOT_START, &args, "mac")
        .expect_err("stopped first");
    assert_eq!(why(&e), Some("bad_job"));
    args["job"] = json!("../up");
    let e = fleet
        .member
        .call(NODE_BOT_START, &args, "mac")
        .expect_err("bad id");
    assert_eq!(why(&e), Some("bad_job"));
    assert!(lock(&brain.homes).is_empty());
    assert_eq!(homes_left(&d), 0);
}

#[test]
fn a_member_sweeps_its_homes_once_per_process() {
    let d = dir();
    let _first = link(&d.0, maker());
    let live = d.0.join("member").join("homes").join("r1-0-0");
    std::fs::create_dir_all(&live).expect("live home");
    let _second = link(&d.0, maker());
    assert!(live.exists(), "a second start keeps running homes");
}
