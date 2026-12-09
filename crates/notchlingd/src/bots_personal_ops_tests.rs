use super::*;
use notchling_engine::bots::personal::turns::{BrainEvent, FakeSpawner};
use notchling_local_api::{ClientKind, Tier};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root() -> Root {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nl-personal-ops-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    Root(dir)
}

fn app() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::Node,
        peer: None,
        pid: None,
    }
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Node,
        peer: None,
        pid: Some(7),
    }
}

type Jobs = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

fn held() -> (Spawn, Jobs) {
    let jobs: Jobs = Arc::new(Mutex::new(Vec::new()));
    let keep = jobs.clone();
    let spawn: Spawn = Arc::new(move |job| keep.lock().expect("jobs").push(job));
    (spawn, jobs)
}

fn ops_on(dir: &std::path::Path, on: bool, spawn: Spawn) -> Arc<PersonalOps> {
    PersonalOps::new(
        dir.to_path_buf(),
        SwitchFlag::in_memory("bots", "Bots are off.", on),
        Arc::new(|| 1_000),
        spawn,
    )
}

fn reason(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}

fn installed(dir: &std::path::Path, spawn: Spawn) -> Arc<PersonalOps> {
    let ops = ops_on(dir, true, spawn);
    ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
        .expect("install");
    ops
}

#[test]
fn say_answers_over_a_fake_spawner() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted {
            session: Some("s".into()),
        },
        BrainEvent::Text("Hi.".into()),
        BrainEvent::Done,
    ]])));
    let out = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "hello", "wait": true}),
        )
        .expect("say");
    assert_eq!(out["turn"]["state"], "answered");
    assert_eq!(out["turn"]["reply"], "Hi.");
    let turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    assert_eq!(turns["turns"].as_array().map(Vec::len), Some(1));
    let (home, _) = personal::load(&r.0, "Personal", "assistant").expect("load");
    let steps: Vec<String> = journal::read_day(&home, &journal::day_of(1_000))
        .into_iter()
        .map(|s| s.step)
        .collect();
    assert_eq!(steps, vec!["started", "answered"]);
}

#[test]
fn a_restart_mid_turn_ends_interrupted() {
    let r = root();
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    let out = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "book it"}),
        )
        .expect("say");
    assert_eq!(out["turn"]["state"], "running");
    assert_eq!(jobs.lock().expect("jobs").len(), 1);
    drop(ops);
    jobs.lock().expect("jobs").clear();
    let (spawn, _) = held();
    let again = ops_on(&r.0, true, spawn);
    assert_eq!(again.reconcile(), 1);
    let turns = again
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    assert_eq!(turns["turns"][0]["state"], "interrupted");
    assert_eq!(turns["turns"][0]["reason"], "restart");
}

#[test]
fn a_paused_bots_active_run_stops_and_say_returns_bot_paused() {
    let r = root();
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    let fake = Arc::new(FakeSpawner::new(vec![vec![BrainEvent::Done]]));
    ops.bind_spawner(fake.clone());
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "x"}),
    )
    .expect("say");
    let paused = ops
        .call(
            &app(),
            ops::BOTS_PERSONAL_PAUSE,
            &json!({"bot": "assistant"}),
        )
        .expect("pause");
    assert_eq!(paused["stopped"]["state"], "interrupted");
    assert_eq!(paused["bot"]["paused"], true);
    let held: Vec<_> = jobs.lock().expect("jobs").drain(..).collect();
    assert_eq!(held.len(), 1);
    for job in held {
        job();
    }
    assert!(fake.sent().is_empty());
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "y"}),
        )
        .expect_err("paused");
    assert_eq!(reason(&e), Some("bot_paused"));
    ops.call(
        &app(),
        ops::BOTS_PERSONAL_RESUME,
        &json!({"bot": "assistant"}),
    )
    .expect("resume");
    assert!(ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "y"})
        )
        .is_ok());
}

#[test]
fn a_changed_bot_toml_refuses_say() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let path = r.0.join("bots/homes/Personal/assistant/bot.toml");
    let text = std::fs::read_to_string(&path).expect("read");
    std::fs::write(&path, text.replace("week_share = 10", "week_share = 90")).expect("write");
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x"}),
        )
        .expect_err("changed");
    assert_eq!(reason(&e), Some("bot_files_changed"));
}

#[test]
fn say_is_refused_while_the_bots_switch_is_off() {
    let r = root();
    let (spawn, _) = held();
    installed(&r.0, spawn.clone());
    let off = ops_on(&r.0, false, spawn);
    assert!(off
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x"})
        )
        .is_err());
}

#[test]
fn the_soul_reads_applies_and_reverts_by_version() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let soul = ops
        .call(&app(), ops::BOTS_SOUL_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(soul["version"], 1);
    let text = soul["text"]
        .as_str()
        .expect("text")
        .replace("colour: teal", "colour: blue");
    let applied = ops
        .call(
            &app(),
            ops::BOTS_SOUL_APPLY,
            &json!({"bot": "assistant", "text": text}),
        )
        .expect("apply");
    assert_eq!(applied["version"], 2);
    let back = ops
        .call(
            &app(),
            ops::BOTS_SOUL_APPLY,
            &json!({"bot": "assistant", "to": 1}),
        )
        .expect("revert");
    assert_eq!(back["version"], 3);
    let history = ops
        .call(&app(), ops::BOTS_SOUL_HISTORY, &json!({"bot": "assistant"}))
        .expect("history");
    assert_eq!(history["versions"].as_array().map(Vec::len), Some(3));
    let list = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(list["bots"][0]["colour"], "teal");
    assert_eq!(list["bots"][0]["soulVersion"], 3);
}

#[test]
fn the_ops_have_the_narrowest_tier() {
    let r = root();
    let (spawn, _) = held();
    let ops = ops_on(&r.0, true, spawn);
    assert_eq!(ops.spec(ops::BOTS_SAY), Some(OpSpec::AGENT_ACTS));
    assert_eq!(ops.spec(ops::BOTS_TURNS), Some(OpSpec::AGENT_READ));
    assert_eq!(ops.spec(ops::BOTS_PERSONAL_PAUSE), Some(OpSpec::AGENT_ACTS));
    assert_eq!(ops.spec(ops::BOTS_PERSONAL_RESUME), Some(OpSpec::APP));
    assert_eq!(ops.spec(ops::BOTS_SOUL_APPLY), Some(OpSpec::APP));
    assert_eq!(ops.spec(ops::BOTS_PERSONAL_INSTALL), Some(OpSpec::APP));
}

#[test]
fn an_agent_proposal_waits_and_the_owner_allows_it() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let proposed = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_PROPOSE,
            &json!({"bot": "assistant", "text": "The owner likes green tea"}),
        )
        .expect("propose");
    assert_eq!(proposed["applied"], false);
    let entry = proposed["staged"].as_str().expect("entry").to_string();
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["entries"].as_array().map(Vec::len), Some(0));
    assert_eq!(got["staged"].as_array().map(Vec::len), Some(1));
    let allowed = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_APPLY,
            &json!({"bot": "assistant", "approve": entry}),
        )
        .expect("apply");
    assert_eq!(allowed["applied"], true);
    let rule = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_APPLY,
            &json!({"bot": "assistant", "text": "Always answer in Vietnamese"}),
        )
        .expect_err("rule");
    assert_eq!(reason(&rule), Some("memory_is_a_rule"));
}

#[test]
fn a_fact_deleted_on_disk_comes_back_at_the_next_turn() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.call(
        &app(),
        ops::BOTS_MEMORY_APPLY,
        &json!({"bot": "assistant", "text": "Lives in Hanoi", "core": "user"}),
    )
    .expect("apply");
    let path = r.0.join("bots/homes/Personal/assistant/memory/USER.md");
    std::fs::write(&path, "").expect("wipe");
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "hi"}),
    )
    .expect("say");
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.contains("Lives in Hanoi"));
    let undo = ops.call(
        &app(),
        ops::BOTS_MEMORY_UNDO,
        &json!({"bot": "assistant", "forget": "m1"}),
    );
    assert!(undo.is_ok());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "");
}

#[test]
fn a_turn_past_the_days_cap_is_refused() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![
        vec![
            BrainEvent::Accepted { session: None },
            BrainEvent::Done
        ];
        61
    ])));
    for _ in 0..60 {
        ops.call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x", "wait": true}),
        )
        .expect("say");
    }
    let e = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x", "wait": true}),
        )
        .expect_err("cap");
    assert_eq!(reason(&e), Some("cap_chat_turns"));
}

#[test]
fn an_agent_sees_only_its_own_organization_and_masked_text() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Text(format!("key {token}")),
        BrainEvent::Done,
    ]])));
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "hello", "wait": true}),
    )
    .expect("say");
    let org = Arc::new(Mutex::new(None::<String>));
    let seen = org.clone();
    ops.bind_who(Arc::new(move |_| seen.lock().expect("org").clone()));
    let turns = ops
        .call(&agent(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("own organization");
    assert!(!turns.to_string().contains(&token));
    let app_turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("app");
    assert!(app_turns.to_string().contains(&token));
    let alias = ops
        .call(
            &app(),
            ops::BOTS_TURNS,
            &json!({"bot": "assistant", "organization": "PERSONAL"}),
        )
        .expect("alias");
    assert_eq!(alias["turns"].as_array().map(Vec::len), Some(1));
    *org.lock().expect("org") = Some("Work".into());
    let list = ops
        .call(&agent(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(list["bots"].as_array().map(Vec::len), Some(0));
    for (op, args) in [
        (ops::BOTS_TURNS, json!({"bot": "assistant"})),
        (
            ops::BOTS_TURNS,
            json!({"bot": "assistant", "organization": "personal"}),
        ),
        (ops::BOTS_SOUL_GET, json!({"bot": "assistant"})),
        (ops::BOTS_MEMORY_GET, json!({"bot": "assistant"})),
        (ops::BOTS_PERSONAL_PAUSE, json!({"bot": "assistant"})),
        (
            ops::BOTS_SAY,
            json!({"bot": "assistant", "text": "hi", "organization": "personal"}),
        ),
    ] {
        let e = ops.call(&agent(), op, &args).expect_err(op);
        assert_eq!(reason(&e), Some("bot_not_found"), "{op}");
    }
}
