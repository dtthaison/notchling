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
        Ok((vec![choice("claude", "a"), choice("codex", "a")], h))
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
    assert_eq!(e.message, notchling_locale::bots::assistant_brain_held());
}

#[test]
fn stop_kills_the_running_brain_of_that_conversation() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![BrainEvent::Done]])));
    let killed: Arc<Mutex<Vec<std::path::PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = killed.clone();
    ops.bind_killer(Arc::new(move |home: &std::path::Path| {
        keep.lock().expect("killed").push(home.to_path_buf());
        true
    }));
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "long job"}),
    )
    .expect("say");
    let out = ops
        .call(
            &app(),
            ops::BOTS_PERSONAL_STOP,
            &json!({"bot": "assistant"}),
        )
        .expect("stop");
    assert!(out["stopped"].is_object());
    let killed = killed.lock().expect("killed").clone();
    assert_eq!(killed.len(), 1);
    assert!(killed[0].ends_with("assistant"));
}

#[test]
fn the_pool_is_read_without_holding_the_conversation() {
    use notchling_engine::bots::personal::brain::Choice;
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Done,
    ]])));
    let me: Arc<std::sync::OnceLock<std::sync::Weak<PersonalOps>>> =
        Arc::new(std::sync::OnceLock::new());
    let _ = me.set(Arc::downgrade(&ops));
    let free = Arc::new(Mutex::new(None::<bool>));
    let (seen, mine) = (free.clone(), me.clone());
    ops.bind_pool(Arc::new(move |_role: &str, _now: i64| {
        let ops = mine.get().and_then(std::sync::Weak::upgrade).expect("ops");
        let bot = personal::home_for(&ops.data, PERSONAL_ID, "assistant").expect("home");
        let lock = ops.lock_of(&bot).expect("lock");
        let bot_free = lock.try_lock().is_ok();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(
                ops.call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
                    .is_ok(),
            );
        });
        let ok = rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap_or(false);
        *seen.lock().expect("free") = Some(ok && bot_free);
        let c = Choice {
            tool: "codex".into(),
            account: "a".into(),
            model: "m".into(),
            effort: "high".into(),
            window: None,
        };
        Ok((vec![c], Vec::new()))
    }));
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "x", "wait": true}),
    )
    .expect("say");
    assert_eq!(*free.lock().expect("free"), Some(true));
}

#[test]
fn a_pool_that_cannot_be_read_says_the_brains_are_unavailable() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_pool(Arc::new(|_role: &str, _now: i64| {
        Err("brain_timeout".to_string())
    }));
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x", "wait": true}),
        )
        .expect_err("unavailable");
    assert_eq!(reason(&e), Some("brain_unavailable"));
    assert_eq!(
        e.data.as_ref().and_then(|d| d["error"].as_str()),
        Some("brain_timeout")
    );
    assert_eq!(
        e.message,
        notchling_locale::bots::assistant_brain_unavailable()
    );
}

#[test]
fn a_paused_bot_refuses_before_the_pool_is_read() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let asked = Arc::new(Mutex::new(0_usize));
    let count = asked.clone();
    ops.bind_pool(Arc::new(move |_role: &str, _now: i64| {
        *count.lock().expect("asked") += 1;
        Err("brain_timeout".to_string())
    }));
    ops.call(
        &app(),
        ops::BOTS_PERSONAL_PAUSE,
        &json!({"bot": "assistant"}),
    )
    .expect("pause");
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x", "wait": true}),
        )
        .expect_err("paused");
    assert_eq!(reason(&e), Some("bot_paused"));
    assert_eq!(*asked.lock().expect("asked"), 0);
}

#[test]
fn the_list_says_which_bot_is_working() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    let working = || {
        ops.call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
            .expect("list")["bots"][0]["working"]
            .as_bool()
    };
    assert_eq!(working(), Some(false));
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "book it"}),
    )
    .expect("say");
    assert_eq!(working(), Some(true));
    ops.call(
        &app(),
        ops::BOTS_PERSONAL_STOP,
        &json!({"bot": "assistant"}),
    )
    .expect("stop");
    assert_eq!(working(), Some(false));
}
