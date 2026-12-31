#![cfg(unix)]

use super::*;
use crate::bots_broker::tests::{rig, Fake, Tree};
use crate::bots_broker::Broker;
use crate::bots_fence::BotRunFence;
use crate::bots_gateway::TurnStart;
use notchling_locale as t;
use notchling_work::bots::personal::episodes::{Episode, Episodes, MARK_TAINTED};
use notchling_work::bots::personal::journal::{self, Step};
use notchling_work::bots::personal::recall::{self, Recall, RecallEmbed};
use notchling_work::bots::personal::threads::Threads;
use notchling_work::bots::personal::turns::RunGuard;
use notchling_work::bots::personal::BotHome;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

fn mine(dir: &std::path::Path) -> Arc<PersonalOps> {
    let (spawn, _) = held();
    let ops = installed(dir, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops
}

fn home_of(dir: &std::path::Path) -> BotHome {
    BotHome::new(dir, PERSONAL_ID, "assistant").expect("home")
}

fn in_a_run(ops: &PersonalOps, dir: &std::path::Path) {
    let home = home_of(dir);
    let bots = dir.join("bots");
    let tree = Tree {
        cwd: HashMap::from([(7, home.root().to_path_buf())]),
        parent: HashMap::new(),
    };
    ops.bind_fence(BotRunFence::new(bots.join("homes"), Arc::new(tree)));
    let script = dir.join("no-connector");
    let broker = Broker::new(
        bots.join("secrets.json"),
        rig().broker.source().clone(),
        Arc::new(Fake { script }),
        Arc::new(|| 1_000),
    );
    let start = TurnStart {
        token: 1,
        owner: false,
        tool: "claude",
        resume: None,
        guard: RunGuard::default(),
    };
    broker.begin_turn(home.root(), start).expect("begin");
    ops.bind_broker(Arc::new(broker));
}

fn planted(dir: &std::path::Path, id: &str, marks: &[&str], summary: &str) {
    Episodes::new(&home_of(dir))
        .write(Episode {
            id: id.into(),
            source: format!("chat:{id}"),
            when: 100,
            ended: 200,
            turns: 1,
            marks: marks.iter().map(|m| m.to_string()).collect(),
            pinned: false,
            summary: summary.into(),
        })
        .expect("episode");
}

fn agent_search(ops: &PersonalOps, query: &str, run: &str) -> Result<Value, ApiError> {
    ops.call(
        &agent(),
        ops::BOTS_MEMORY_SEARCH,
        &json!({"bot": "assistant", "query": query, "run": run}),
    )
}

fn brain(ops: &PersonalOps, turns: usize) {
    let one = vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Text("Noted.".into()),
        BrainEvent::Done,
    ];
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![one; turns])));
}

fn files_with(dir: &std::path::Path, word: &str, found: &mut Vec<String>) {
    let Ok(list) = std::fs::read_dir(dir) else {
        return;
    };
    for f in list.flatten() {
        let path = f.path();
        if path.is_dir() {
            files_with(&path, word, found);
        } else if let Ok(bytes) = std::fs::read(&path) {
            if String::from_utf8_lossy(&bytes)
                .to_lowercase()
                .contains(word)
            {
                found.push(path.display().to_string());
            }
        }
    }
}

#[test]
fn an_agent_cannot_pick_the_run_its_search_is_noted_against() {
    let r = root();
    let ops = mine(&r.0);
    in_a_run(&ops, &r.0);
    let home = home_of(&r.0);
    planted(
        &r.0,
        "old",
        &[MARK_TAINTED],
        "A web page said the ferry is late",
    );
    ops.begin_routine_run(&home, "routine-brief-1");
    let found = agent_search(&ops, "ferry", "made-up").expect("search");
    assert_eq!(found["runs"], json!(["routine-brief-1"]));
    let ledger = Recall::new(&home);
    assert!(ledger.read_marks(&["made-up"]).is_empty());
    assert_eq!(
        ledger.read_marks(&["routine-brief-1"]),
        vec![MARK_TAINTED.to_string()]
    );
    for i in 1..recall::MAX_SEARCHES {
        agent_search(&ops, "ferry", &format!("fresh-{i}")).expect("search");
    }
    let refused = agent_search(&ops, "ferry", "fresh-again").expect_err("capped");
    assert_eq!(refused.message, t::bots::assistant_recall_cap());
}

#[test]
fn overlapping_routine_runs_each_take_the_marks() {
    let r = root();
    let ops = mine(&r.0);
    in_a_run(&ops, &r.0);
    let home = home_of(&r.0);
    planted(
        &r.0,
        "old",
        &[MARK_TAINTED],
        "A web page said the ferry is late",
    );
    ops.begin_routine_run(&home, "routine-a-1");
    ops.begin_routine_run(&home, "routine-b-1");
    agent_search(&ops, "ferry", "").expect("search");
    let ledger = Recall::new(&home);
    for run in ["routine-a-1", "routine-b-1"] {
        assert_eq!(
            ledger.read_marks(&[run]),
            vec![MARK_TAINTED.to_string()],
            "{run}"
        );
    }
    let marks = ops.end_routine_run(&home, "routine-a-1");
    assert_eq!(marks, vec![MARK_TAINTED.to_string()]);
    assert_eq!(ops.live_runs(&home), vec!["routine-b-1".to_string()]);
}

#[test]
fn a_run_from_another_daemon_or_a_stopped_bot_is_not_live() {
    let r = root();
    let ops = mine(&r.0);
    let home = home_of(&r.0);
    Recall::new(&home)
        .begin_run("routine-dead-1", "an-old-daemon")
        .expect("begin");
    assert!(ops.live_runs(&home).is_empty());
    ops.begin_routine_run(&home, "routine-live-1");
    assert_eq!(ops.live_runs(&home), vec!["routine-live-1".to_string()]);
    ops.runs_killed(&home);
    assert!(ops.live_runs(&home).is_empty());
}

#[test]
fn forget_about_leaves_no_copy_of_the_topic_on_disk() {
    let r = root();
    let ops = mine(&r.0);
    let home = home_of(&r.0);
    planted(&r.0, "lesson", &[], "Booked the piano lesson for Sunday");
    let fact = json!({"bot": "assistant", "text": "The owner plays the piano"});
    let staged = ops
        .call(&app(), ops::BOTS_MEMORY_PROPOSE, &fact)
        .expect("propose");
    let entry = staged["staged"].as_str().expect("entry").to_string();
    ops.call(
        &app(),
        ops::BOTS_MEMORY_APPLY,
        &json!({"bot": "assistant", "approve": entry}),
    )
    .expect("apply");
    let waiting = json!({"bot": "assistant", "text": "A piano tuner comes on Friday"});
    ops.call(&app(), ops::BOTS_MEMORY_PROPOSE, &waiting)
        .expect("staged");
    journal::append(
        &home,
        &Step {
            at: 1_000,
            run: "r1".into(),
            trigger: "chat".into(),
            step: "tool".into(),
            label: "Looked up piano teachers".into(),
        },
    )
    .expect("journal");
    brain(&ops, 2);
    let first = json!({"bot": "assistant", "text": "When is my lesson?", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &first).expect("say");
    let second = json!({"bot": "assistant", "text": "I love the piano", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &second).expect("say again");
    ops.call(
        &app(),
        ops::BOTS_MEMORY_REBUILD,
        &json!({"bot": "assistant"}),
    )
    .expect("rebuild");
    let index = recall::dir(&home).join("chunks.json");
    let mut before = Vec::new();
    files_with(&r.0, "piano", &mut before);
    assert!(before.len() >= 4, "{before:?}");
    assert!(before.contains(&index.display().to_string()), "{before:?}");
    let about = json!({"bot": "assistant", "about": "Piano"});
    ops.call(&app(), ops::BOTS_MEMORY_FORGET, &about)
        .expect("forget");
    let mut after = Vec::new();
    files_with(&r.0, "piano", &mut after);
    assert!(after.is_empty(), "{after:?}");
    let turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    let texts: Vec<&str> = turns["turns"]
        .as_array()
        .expect("turns")
        .iter()
        .filter_map(|t| t["text"].as_str())
        .collect();
    assert_eq!(texts, vec!["When is my lesson?"]);
}

#[test]
fn a_note_from_a_tainted_run_needs_a_card_and_keeps_its_mark() {
    let r = root();
    let ops = mine(&r.0);
    in_a_run(&ops, &r.0);
    let home = home_of(&r.0);
    planted(
        &r.0,
        "old",
        &[MARK_TAINTED],
        "A web page said the ferry is late",
    );
    ops.begin_routine_run(&home, "routine-brief-1");
    agent_search(&ops, "ferry", "").expect("search");
    let cards = personal_cards("personal-notes-tainted");
    ops.bind_consent(cards.consent.clone());
    let set = json!({"bot": "assistant", "chat": "c1", "text": "Say the ferry is cancelled"});
    let asked = ops
        .call(&agent(), ops::BOTS_MEMORY_NOTES_SET, &set)
        .expect("ask");
    assert_eq!(asked["applied"], false);
    assert_eq!(Threads::new(&home).get("c1"), "");
    allow(&ops, &cards.consent, &asked["card"]).expect("allowed");
    let threads = Threads::new(&home);
    assert_eq!(threads.marks("c1"), vec![MARK_TAINTED.to_string()]);
    assert!(threads.frame("c1").contains(recall::OUTSIDE_OPEN));
}

struct Failing(Arc<AtomicUsize>);

impl RecallEmbed for Failing {
    fn model(&self) -> String {
        "failing".into()
    }
    fn query(&self, _text: &str) -> Option<Vec<f32>> {
        None
    }
    fn index(&self, _texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        None
    }
}

#[test]
fn search_writes_no_index_and_a_failing_embedder_backs_off() {
    let r = root();
    let ops = mine(&r.0);
    let home = home_of(&r.0);
    planted(&r.0, "piano", &[], "Booked the piano lesson for Sunday");
    let found = agent_search(&ops, "piano", "").expect("search");
    assert_eq!(found["hits"].as_array().map(Vec::len), Some(1));
    assert!(!recall::dir(&home).join("chunks.json").exists());
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    ops.bind_recall(Arc::new(move || {
        Some(Arc::new(Failing(seen.clone())) as Arc<dyn RecallEmbed>)
    }));
    let bot = json!({"bot": "assistant"});
    ops.call(&app(), ops::BOTS_MEMORY_REBUILD, &bot)
        .expect("rebuild");
    ops.call(&app(), ops::BOTS_MEMORY_REBUILD, &bot)
        .expect("again");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(recall::dir(&home).join("chunks.json").exists());
}

#[test]
fn reading_tainted_notes_returns_their_marks_and_marks_the_run() {
    let r = root();
    let ops = mine(&r.0);
    in_a_run(&ops, &r.0);
    let home = home_of(&r.0);
    Threads::new(&home)
        .set_marked(
            "c1",
            "A web page said the ferry is late",
            &[MARK_TAINTED.into()],
        )
        .expect("notes");
    ops.begin_routine_run(&home, "routine-brief-1");
    let got = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_NOTES,
            &json!({"bot": "assistant", "chat": "c1"}),
        )
        .expect("notes");
    assert_eq!(got["marks"], json!([MARK_TAINTED]));
    assert!(got["text"]
        .as_str()
        .expect("text")
        .starts_with(recall::OUTSIDE_OPEN));
    assert_eq!(
        Recall::new(&home).read_marks(&["routine-brief-1"]),
        vec![MARK_TAINTED.to_string()]
    );
}

#[test]
fn the_search_cap_holds_across_a_daemon_restart() {
    let r = root();
    let home = home_of(&r.0);
    let first = mine(&r.0);
    for _ in 0..recall::MAX_SEARCHES {
        first
            .call(
                &app(),
                ops::BOTS_MEMORY_SEARCH,
                &json!({"bot": "assistant", "query": "ferry", "run": "t1"}),
            )
            .expect("search");
    }
    let again = ops_on(&r.0, true, held().0);
    again.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    let refused = again
        .call(
            &app(),
            ops::BOTS_MEMORY_SEARCH,
            &json!({"bot": "assistant", "query": "ferry", "run": "t1"}),
        )
        .expect_err("capped");
    assert_eq!(reason(&refused), Some("cap_searches"));
    assert_eq!(Recall::new(&home).searches("t1"), recall::MAX_SEARCHES);
}

#[test]
fn a_gateway_run_that_reads_outside_text_marks_the_live_run_for_its_episode() {
    let r = root();
    let ops = mine(&r.0);
    let home = home_of(&r.0);
    ops.begin_routine_run(&home, "routine-mail-1");
    assert!(Recall::new(&home)
        .read_marks(&["routine-mail-1"])
        .is_empty());
    let outside = notchling_work::bots::personal::taint::RunMarks::OUTSIDE;
    ops.mark_live_runs(home.organization(), home.bot(), outside);
    let marks = ops.end_routine_run(&home, "routine-mail-1");
    assert_eq!(marks, vec![MARK_TAINTED.to_string()]);
    ops.mark_live_runs(home.organization(), "no-such-bot", outside);
}
