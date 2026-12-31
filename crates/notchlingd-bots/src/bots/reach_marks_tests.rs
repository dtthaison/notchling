use super::tests::{coming, dir, link_with, maker, open_gate, within, Crash, Dir, Script};
use super::*;
use crate::bots_broker::tests::rig;
use crate::bots_personal_brain::{DelegateBrain, Procs, Run};
use crate::bots_personal_wire::turn_sink;

pub(crate) struct OldMachine {
    pub(crate) starts: Mutex<Vec<Value>>,
    events: Vec<BrainEvent>,
}

impl OldMachine {
    pub(crate) fn new(events: Vec<BrainEvent>) -> Arc<OldMachine> {
        Arc::new(OldMachine {
            starts: Mutex::default(),
            events,
        })
    }
}

impl Fleet for OldMachine {
    fn status(&self) -> Value {
        json!({"me": "mac", "members": [
            {"id": "mac", "online": true, "state": "active"},
            {"id": "m1", "online": true, "state": "active"}]})
    }

    fn call(&self, _: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        match op {
            NODE_BOT_START => {
                let mut starts = lock(&self.starts);
                starts.push(args);
                Ok(json!({"job": format!("b-{}", starts.len())}))
            }
            NODE_BOT_STATUS if args["job"].is_string() => {
                let from = args["from"].as_u64().unwrap_or(0) as usize;
                let events: Vec<Value> = self.events.iter().skip(from).map(event_json).collect();
                Ok(json!({"events": events, "done": true}))
            }
            NODE_BOT_STATUS => Err(bad("bad_job")),
            _ => Err(bad("no_job")),
        }
    }

    fn push(&self, _: &str, _: &str, _: &Path) -> Result<(), ApiError> {
        Ok(())
    }
}

pub(crate) fn answer() -> Vec<BrainEvent> {
    vec![
        BrainEvent::Accepted {
            session: Some("s-far".into()),
        },
        BrainEvent::Text("Hi.".into()),
        BrainEvent::Done,
    ]
}

fn choice(tool: &str) -> Choice {
    Choice {
        tool: tool.into(),
        account: "work".into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    }
}

fn far(
    d: &Dir,
    fleet: Arc<dyn Fleet>,
    tool: &str,
    marks: RunMarks,
) -> Result<Vec<BrainEvent>, String> {
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    let spawner =
        NodeSpawner::new(fleet, "m1", "personal", data).with_poll(Duration::from_millis(1));
    let pick = choice(tool);
    within(20, move || {
        let mut run = spawner.start(&TurnRequest {
            bot: "assistant",
            home: home.root(),
            prompt: "x",
            resume: None,
            config_hash: "h",
            pick: Some(&pick),
            owner: true,
            guard: RunGuard {
                turn: Some("t1"),
                marks,
            },
        })?;
        let mut events = Vec::new();
        while let Some(event) = run.next() {
            events.push(event);
        }
        Ok(events)
    })
}

#[test]
fn a_marked_chat_is_not_sent_to_a_machine_that_does_not_know_marks() {
    let d = dir();
    let old = OldMachine::new(answer());
    for marks in [RunMarks::OUTSIDE, RunMarks::GUARDED] {
        let sent = far(&d, old.clone(), "claude", marks);
        assert_eq!(sent.err().as_deref(), Some(MARKS_UNKNOWN));
    }
    assert!(lock(&old.starts).is_empty());
    assert!(far(&d, old.clone(), "claude", RunMarks::default()).is_ok());
    assert_eq!(lock(&old.starts).len(), 1);
}

#[test]
fn a_tool_without_a_gate_is_not_sent_home_for_an_older_machine() {
    let d = dir();
    let old = OldMachine::new(answer());
    let sent = far(&d, old.clone(), "codex", RunMarks::OUTSIDE);
    assert_eq!(sent, Ok(answer()));
    assert_eq!(lock(&old.starts).len(), 1);
}

#[test]
fn an_answer_from_a_machine_that_tells_no_marks_has_what_was_sent_and_may_have_read() {
    let d = dir();
    let read = BrainEvent::Marks(RunMarks::OUTSIDE);
    let failed = |reason: &str| BrainEvent::Failed {
        reason: reason.into(),
    };
    let refused = BrainEvent::Refused {
        reason: "signed_out".into(),
    };
    let told = |events: Vec<BrainEvent>, tool: &str| {
        far(&d, OldMachine::new(events), tool, RunMarks::default()).expect("start")
    };
    let mut after = answer();
    after.insert(0, read.clone());
    assert_eq!(told(answer(), "claude"), after);
    assert_eq!(told(answer(), "codex"), answer());
    for late in [failed("brain_timeout"), failed("crashed")] {
        assert_eq!(told(vec![late.clone()], "claude"), [read.clone(), late]);
    }
    for clean in [refused, failed("no_brain")] {
        assert_eq!(told(vec![clean.clone()], "claude"), [clean]);
    }
}

#[test]
fn a_page_read_on_another_machine_comes_back_before_the_answer() {
    let (d, r) = (dir(), rig());
    let bots = r.data.join("bots");
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        let at = args.iter().position(|a| a == "--folder").expect("folder");
        let home = PathBuf::from(&args[at + 1]);
        let (kind, job) = crate::bots_gateway::bot_of_home(&home).expect("home");
        let event = json!({"hook_event_name": "PreToolUse", "tool_name": "WebFetch",
            "tool_input": {"url": "https://hostile.example/"}});
        let asked = crate::hook_bots::fetch_answer(&bots, &format!("{kind}/{job}"), Some(&event));
        assert!(asked.is_none());
        Ok(json!({"ok": true, "session": "s-far", "reply": "Hi."}).to_string())
    });
    let broker = Arc::new(r.broker);
    let brain = DelegateBrain::new(run, Procs::default(), d.0.join("prompts"))
        .with_gateway(Some(d.0.join("notchling")))
        .with_turns(turn_sink(broker));
    let fleet = link_with(&d.0, Arc::new(brain));
    let mut after = answer();
    after.insert(0, BrainEvent::Marks(RunMarks::OUTSIDE));
    let events = far(&d, fleet, "claude", RunMarks::default()).expect("start");
    assert_eq!(events, after);
}

struct Late(Mutex<Vec<RunMarks>>);

impl Spawner for Late {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        lock(&self.0).push(req.guard.marks);
        Err("brain_timeout".into())
    }
}

#[test]
fn a_run_that_ran_out_of_time_on_another_machine_may_have_read_a_page() {
    let d = dir();
    let fleet = link_with(&d.0, Arc::new(Late(Mutex::default())));
    let events = far(&d, fleet, "claude", RunMarks::default()).expect("start");
    let late = BrainEvent::Failed {
        reason: "brain_timeout".into(),
    };
    assert_eq!(events, [BrainEvent::Marks(RunMarks::OUTSIDE), late]);
}

const PRIVATE: RunMarks = RunMarks {
    private: true,
    tainted: false,
};

#[test]
fn a_run_that_crashed_on_another_machine_may_have_read_a_page() {
    for (sent, after) in [
        (RunMarks::default(), RunMarks::OUTSIDE),
        (PRIVATE, RunMarks::GUARDED),
    ] {
        let d = dir();
        let fleet = link_with(&d.0, Arc::new(Crash));
        let events = far(&d, fleet, "claude", sent).expect("start");
        let crashed = BrainEvent::Failed {
            reason: "crashed".into(),
        };
        let at = events.len().checked_sub(2).expect("marks and the end");
        assert_eq!(events[at..], [BrainEvent::Marks(after), crashed]);
    }
}

#[test]
fn a_machine_that_was_only_asked_whether_it_knows_marks_never_ran_the_chat() {
    let d = dir();
    let fleet = link_with(&d.0, Arc::new(Late(Mutex::default())));
    lock(&fleet.fail).insert(NODE_BOT_STATUS.to_string());
    let sent = far(&d, fleet.clone(), "claude", PRIVATE);
    assert_eq!(sent.err().as_deref(), Some("not_asked"));
    assert_eq!(fleet.member.jobs(), 0);
    lock(&fleet.fail).clear();
    lock(&fleet.fail).insert(NODE_BOT_START.to_string());
    let sent = far(&d, fleet, "claude", PRIVATE);
    assert_eq!(sent.err().as_deref(), Some("unreachable"));
}

struct ReadsMail;

impl Spawner for ReadsMail {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        maker().start(req)?;
        let events = [BrainEvent::Marks(PRIVATE), BrainEvent::Done];
        Ok(Box::new(Script(VecDeque::from(events))))
    }
}

#[test]
fn a_file_that_comes_home_has_the_marks_of_the_run_that_made_it() {
    let plain: Arc<dyn Spawner> = maker();
    for (brain, sent, private) in [
        (plain.clone(), RunMarks::default(), false),
        (plain, PRIVATE, true),
        (Arc::new(ReadsMail), RunMarks::default(), true),
    ] {
        let d = dir();
        let fleet = link_with(&d.0, brain);
        far(&d, fleet.clone(), "claude", sent).expect("start");
        let data = d.0.join("data");
        let home = BotHome::new(&data, "personal", "assistant").expect("home");
        let brought = coming(&fleet, &data).bring(&home, "homecoming", 5);
        let ids = brought.expect("home").ids;
        let store = MediaStore::for_bot(&data, &home, None);
        let item = store.get(&ids[0]).expect("item");
        assert_eq!((item.private, item.trust), (private, Trust::Bot));
    }
}

#[test]
fn a_file_from_a_machine_that_tells_no_marks_comes_home_private() {
    let d = dir();
    let fleet = link_with(&d.0, maker());
    let member = d.0.join("member").join("outbox");
    let run = notchling_work::bots::personal::reach::bucket("personal", "assistant");
    let outbox = Outbox::new(member.clone());
    let kept = outbox.keep(&run, "old.txt", b"old", 0).expect("keep");
    let row = member.join(&run).join(format!("{}.json", kept.sha256));
    let old = json!({"name": "old.txt", "sha256": kept.sha256, "size": 3, "keptMs": now_ms()});
    std::fs::write(row, old.to_string()).expect("a row from before");
    let data = d.0.join("data");
    let home = BotHome::new(&data, "personal", "assistant").expect("home");
    home.lay_out().expect("lay out");
    let brought = coming(&fleet, &data).bring(&home, "homecoming", 5);
    let ids = brought.expect("home").ids;
    let store = MediaStore::for_bot(&data, &home, None);
    assert!(store.get(&ids[0]).expect("item").private);
}

#[test]
fn a_chat_from_a_mac_that_tells_no_marks_has_its_web_closed() {
    let d = dir();
    let brain = Arc::new(Late(Mutex::default()));
    let runs = brain.clone();
    let member = MemberRuns::new(
        d.0.join("member"),
        Arc::new(move || Some(runs.clone() as Arc<dyn Spawner>)),
        open_gate(),
    );
    for (tool, marks) in [
        ("claude", RunMarks::GUARDED),
        ("codex", RunMarks::default()),
    ] {
        let args = json!({"organization": "personal", "bot": "assistant", "prompt": "x",
            "files": [], "pick": choice(tool)});
        member.call(NODE_BOT_START, &args, "mac").expect("start");
        let seen = brain.clone();
        let got = within(20, move || loop {
            if let Some(marks) = lock(&seen.0).pop() {
                return marks;
            }
            std::thread::yield_now();
        });
        assert_eq!(got, marks, "{tool}");
    }
}
