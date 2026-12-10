use super::tests::*;
use super::*;
use notchling_engine::bots::personal::turns::{BrainEvent, FakeSpawner};

type Reported = Arc<Mutex<Vec<(String, Option<i64>)>>>;

#[test]
fn new_chat_starts_a_new_session_and_a_lost_one_is_rebuilt() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let answer = |s: &str| {
        vec![
            BrainEvent::Accepted {
                session: Some(s.into()),
            },
            BrainEvent::Text("Ok.".into()),
            BrainEvent::Done,
        ]
    };
    let fake = Arc::new(FakeSpawner::new(vec![
        answer("s1"),
        answer("s2"),
        vec![BrainEvent::Lost],
        answer("s3"),
    ]));
    ops.bind_spawner(fake.clone());
    let say = |text: &str| {
        ops.call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": text, "wait": true}),
        )
        .expect("say")
    };
    say("one");
    assert_eq!(ops.spec(ops::BOTS_CHAT_NEW), Some(OpSpec::AGENT_ACTS));
    ops.call(&app(), ops::BOTS_CHAT_NEW, &json!({"bot": "assistant"}))
        .expect("new chat");
    let turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    assert_eq!(turns["currentFrom"], Value::Null);
    let second = say("two");
    say("three");
    let fourth = say("four");
    let sent = fake.sent();
    assert_eq!(sent[1], ("two".to_string(), None));
    assert_eq!(sent[2].1.as_deref(), Some("s2"));
    assert_eq!(sent[3].1, None);
    assert!(sent[3].0.contains("two"));
    assert!(!sent[3].0.contains("one"));
    assert_eq!(fourth["turn"]["note"], "rebuilt");
    let turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    assert_eq!(turns["currentFrom"], second["turn"]["id"]);
}

#[test]
fn the_brain_is_picked_from_the_pool_before_the_turn_and_a_full_hold_waits() {
    use notchling_engine::bots::personal::brain::{Choice, Hold};
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let fake = Arc::new(FakeSpawner::new(vec![
        vec![BrainEvent::Accepted { session: None }, BrainEvent::Done],
        vec![
            BrainEvent::Accepted { session: None },
            BrainEvent::Text("Half".into()),
            BrainEvent::Limit {
                reset_at: Some(3_000),
            },
        ],
    ]));
    ops.bind_spawner(fake);
    let choice = |tool: &str, account: &str| Choice {
        tool: tool.into(),
        account: account.into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    };
    let held_until = Arc::new(Mutex::new(vec![("claude", 5_000_i64)]));
    let holds = held_until.clone();
    ops.bind_pool(Arc::new(move |role: &str, _now: i64| {
        assert_eq!(role, "judge");
        let h = holds
            .lock()
            .expect("holds")
            .iter()
            .map(|(tool, until)| Hold {
                tool: (*tool).into(),
                account: "a".into(),
                model: None,
                until: *until,
            })
            .collect();
        (vec![choice("claude", "a"), choice("codex", "a")], h)
    }));
    let out = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x", "wait": true}),
        )
        .expect("say");
    assert_eq!(out["turn"]["brain"], "codex:a");
    assert_eq!(out["turn"]["movedFrom"], "claude:a");
    assert_eq!(out["turn"]["movedUntil"], 5_000);
    let reported: Reported = Arc::new(Mutex::new(Vec::new()));
    let sink = reported.clone();
    ops.bind_holds(Arc::new(move |brain: &str, until: Option<i64>| {
        sink.lock().expect("sink").push((brain.to_string(), until));
    }));
    let limited = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "z", "wait": true}),
        )
        .expect("say");
    assert_eq!(limited["turn"]["state"], "interrupted");
    assert_eq!(
        reported.lock().expect("sink").clone(),
        vec![("codex:a".to_string(), Some(3_000))]
    );
    held_until.lock().expect("holds").push(("codex", 3_000));
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "y", "wait": true}),
        )
        .expect_err("held");
    assert_eq!(reason(&e), Some("brain_held"));
}
