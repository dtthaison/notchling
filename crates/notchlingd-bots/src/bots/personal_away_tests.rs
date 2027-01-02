use notchling_work::bots::personal::brain::Hold;
use notchling_work::bots::personal::reach::Member;

use super::*;
use crate::bots_first_asks::FirstAsks;
use crate::bots_reach::marks_tests::OldMachine;

type Before = Box<dyn Fn(&PersonalOps) + Send + Sync>;

struct Away {
    before: Before,
    ops: Mutex<std::sync::Weak<PersonalOps>>,
    starts: Mutex<usize>,
    answer: Result<Vec<BrainEvent>, &'static str>,
}

struct AwayRun(std::vec::IntoIter<BrainEvent>);

impl BrainRun for AwayRun {
    fn next(&mut self) -> Option<BrainEvent> {
        self.0.next()
    }
}

struct Machines(Arc<Away>);

struct Start(Arc<Away>);

impl Spawner for Start {
    fn start(&self, _: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        *self.0.starts.lock().expect("starts") += 1;
        let ops = self.0.ops.lock().expect("ops").upgrade().expect("ops");
        (self.0.before)(&ops);
        match &self.0.answer {
            Ok(events) => Ok(Box::new(AwayRun(events.clone().into_iter()))),
            Err(why) => Err(why.to_string()),
        }
    }
}

impl crate::bots_reach::Reach for Machines {
    fn members(&self, _: &str) -> Vec<Member> {
        let old = OldMachine::new(Vec::new());
        let status = crate::bots_checks::Fleet::status(old.as_ref());
        crate::bots_reach::members_of(&status, &["m1".to_string()])
    }

    fn spawner(&self, _: &str, _: &str, _: Duration) -> Arc<dyn Spawner> {
        Arc::new(Start(self.0.clone()))
    }

    fn fleet(&self) -> Arc<dyn crate::bots_checks::Fleet> {
        OldMachine::new(Vec::new())
    }
}

fn hello(marks: Option<RunMarks>) -> Vec<BrainEvent> {
    let answer = [
        BrainEvent::Accepted {
            session: Some("s-work".into()),
        },
        BrainEvent::Text("Hi.".into()),
        BrainEvent::Done,
    ];
    marks
        .map(BrainEvent::Marks)
        .into_iter()
        .chain(answer)
        .collect()
}

fn away_turn(
    m: &Machine,
    before: impl Fn(&PersonalOps) + Send + Sync + 'static,
    answer: Result<Vec<BrainEvent>, &'static str>,
) -> (Value, usize) {
    let (spawn, jobs) = held();
    let ops = ops_on(&m.root.0, true, spawn);
    let away = Arc::new(Away {
        before: Box::new(before),
        ops: Mutex::new(Arc::downgrade(&ops)),
        starts: Mutex::default(),
        answer,
    });
    ops.bind_reach(Arc::new(Machines(away.clone())));
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![hello(None)])));
    pin(&ops, &["work"]);
    let node = json!({"bot": BOT, "node": "m1"});
    ops.call(&app(), ops::BOTS_PIN, &node).expect("pin");
    let args = json!({"bot": BOT, "text": "x"});
    let said = ops.call(&app(), ops::BOTS_SAY, &args).expect("say");
    let job = jobs.lock().expect("jobs").pop().expect("job");
    job();
    let listed = ops.call(&app(), ops::BOTS_TURNS, &args).expect("turns");
    let mut turns = listed["turns"].as_array().expect("turns").iter();
    let turn = turns.find(|t| t["id"] == said["turn"]["id"]);
    let starts = *away.starts.lock().expect("starts");
    (turn.expect("turn").clone(), starts)
}

#[test]
fn a_far_turn_is_marked_before_it_starts_and_its_answer_clears_or_confirms_it() {
    for (told, after) in [
        (None, RunMarks::default()),
        (Some(RunMarks::OUTSIDE), RunMarks::OUTSIDE),
        (Some(RunMarks::GUARDED), RunMarks::GUARDED),
    ] {
        let m = machine();
        m.turn(&m.daemon(), full(), answered("s-work"));
        assert!(m.of_session("s-work").is_clean());
        let bots = m.bots();
        let as_after_a_restart = move |_: &PersonalOps| {
            let marks = SessionMarks::new(&bots, ORG, BOT);
            let session = MarkKey::Session("s-work".into());
            assert_eq!(marks.of(&[session]), RunMarks::OUTSIDE);
        };
        let (turn, starts) = away_turn(&m, as_after_a_restart, Ok(hello(told)));
        assert_eq!(turn["state"], "answered", "{turn}");
        assert_eq!(starts, 1);
        assert_eq!(m.of_session("s-work"), after, "{told:?}");
    }
}

#[test]
fn a_far_turn_that_was_stopped_or_lost_stays_marked() {
    let stop = |ops: &PersonalOps| {
        ops.call(&app(), ops::BOTS_PERSONAL_STOP, &json!({"bot": BOT}))
            .expect("stop");
    };
    let m = machine();
    m.turn(&m.daemon(), full(), answered("s-work"));
    let (turn, _) = away_turn(&m, stop, Ok(hello(None)));
    assert_eq!(turn["reason"], "stopped", "{turn}");
    assert_eq!(m.of_session("s-work"), RunMarks::OUTSIDE);
    m.ran();
    m.turn(&m.daemon(), full(), answered("s-work"));
    let next = ("work".into(), Some("s-work".into()), true, false);
    assert_eq!(m.ran(), [next]);
    let m = machine();
    m.turn(&m.daemon(), full(), answered("s-work"));
    let (turn, _) = away_turn(&m, |_| {}, Ok(vec![BrainEvent::Lost]));
    assert_eq!(turn["reason"], "session_lost", "{turn}");
    assert_eq!(m.of_session("s-work"), RunMarks::OUTSIDE);
}

#[test]
fn a_machine_that_refuses_a_turn_leaves_it_clean_and_one_that_says_nothing_does_not() {
    for (why, after) in [
        ("bots_off", RunMarks::default()),
        ("no_job", RunMarks::default()),
        ("not_asked", RunMarks::default()),
        ("unreachable", RunMarks::OUTSIDE),
    ] {
        let m = machine();
        m.turn(&m.daemon(), full(), answered("s-work"));
        let (turn, _) = away_turn(&m, |_| {}, Err(why));
        assert_eq!(turn["state"], "answered", "{turn}");
        assert_eq!(m.of_session("s-work"), after, "{why}");
    }
}

#[test]
fn a_far_turn_that_crashed_keeps_what_it_may_have_read() {
    let m = machine();
    m.turn(&m.daemon(), full(), answered("s-work"));
    let crashed = BrainEvent::Failed {
        reason: "crashed".into(),
    };
    let told = vec![BrainEvent::Marks(RunMarks::OUTSIDE), crashed];
    let (turn, _) = away_turn(&m, |_| {}, Ok(told));
    assert_eq!(turn["reason"], "crashed", "{turn}");
    assert_eq!(m.of_session("s-work"), RunMarks::OUTSIDE);
}

#[test]
fn a_turn_whose_mark_can_not_be_saved_does_not_go_to_another_machine() {
    let m = machine();
    let marks = m.marks();
    std::fs::create_dir_all(marks.parent().expect("parent")).expect("parent");
    std::fs::write(&marks, "").expect("a file where the marks go");
    let (turn, starts) = away_turn(&m, |_| {}, Ok(hello(None)));
    assert_eq!(turn["reason"], "guard_unsaved", "{turn}");
    assert_eq!(starts, 0);
}

#[test]
fn a_private_chat_waits_for_claude_and_says_until_when() {
    let m = machine();
    let daemon = m.daemon();
    m.turn(&daemon, full(), reads_mail("s-work"));
    let until = 90_000_000;
    for private in [true, false] {
        if !private {
            daemon.new_chat();
        }
        let ops = ops_on(&m.root.0, true, held().0);
        ops.bind_spawner(Arc::new(FakeSpawner::new(vec![hello(None)])));
        ops.bind_pool(Arc::new(move |_: &str, _: i64| {
            let held = Hold {
                tool: "claude".into(),
                account: "work".into(),
                model: None,
                until,
            };
            let picks = vec![choice("claude", "work"), choice("codex", "home")];
            Ok((picks, vec![held]))
        }));
        let args = json!({"bot": BOT, "text": "x", "wait": true});
        let said = ops.call(&app(), ops::BOTS_SAY, &args);
        if !private {
            assert_eq!(said.expect("say")["turn"]["brain"], "codex:home");
            continue;
        }
        let held = said.expect_err("held");
        let data = held.data.as_ref().expect("data");
        assert_eq!(data["reason"], "brain_held");
        assert_eq!(data["resetAt"], until);
        let when = notchling_engine::limits::text::clock(
            until as f64 / 1000.0,
            1.0,
            notchling_engine::limits::text::Zone::LOCAL,
        );
        assert!(held.message.contains(&when), "{}", held.message);
    }
}

struct Asking {
    asks: FirstAsks,
    at_the_pool: Mutex<Vec<bool>>,
    at_the_turn: Mutex<Vec<bool>>,
}

impl Asking {
    fn waits(&self) -> bool {
        self.asks.of("r", 1.0).is_some()
    }
}

impl Spawner for Asking {
    fn start(&self, _: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        self.at_the_turn.lock().expect("turns").push(self.waits());
        Ok(Box::new(AwayRun(hello(None).into_iter())))
    }
}

#[test]
fn a_question_waits_for_itself_only_from_the_pool_to_its_turn() {
    let m = machine();
    let ops = ops_on(&m.root.0, true, held().0);
    let asking = Arc::new(Asking {
        asks: FirstAsks::default(),
        at_the_pool: Mutex::default(),
        at_the_turn: Mutex::default(),
    });
    ops.bind_spawner(asking.clone());
    let pool = asking.clone();
    ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        pool.at_the_pool.lock().expect("pool").push(pool.waits());
        pool.asks.waits("r", 1.0);
        Ok((vec![choice("codex", "home")], Vec::new()))
    }));
    for text in ["x", "x", "y"] {
        let args = json!({"bot": BOT, "text": text, "wait": true});
        ops.call(&app(), ops::BOTS_SAY, &args).expect("said");
    }
    assert_eq!(
        *asking.at_the_pool.lock().expect("pool"),
        [false, true, false]
    );
    assert_eq!(*asking.at_the_turn.lock().expect("turns"), [true; 3]);
}
