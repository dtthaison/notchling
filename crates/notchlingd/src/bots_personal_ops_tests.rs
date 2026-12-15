use super::*;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::turns::{BrainEvent, FakeSpawner};
use notchling_local_api::{ClientKind, Tier};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) struct Root(pub(super) PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn root() -> Root {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nl-personal-ops-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    Root(dir)
}

pub(super) fn app() -> Caller {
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

pub(super) fn held() -> (Spawn, Jobs) {
    let jobs: Jobs = Arc::new(Mutex::new(Vec::new()));
    let keep = jobs.clone();
    let spawn: Spawn = Arc::new(move |job| keep.lock().expect("jobs").push(job));
    (spawn, jobs)
}

fn ops_on(dir: &std::path::Path, on: bool, spawn: Spawn) -> Arc<PersonalOps> {
    PersonalOps::new(
        dir.to_path_buf(),
        Arc::new(BotStore::open(dir).expect("store")),
        SwitchFlag::in_memory("bots", "Bots are off.", on),
        Arc::new(|| 1_000),
        spawn,
    )
}

pub(super) fn reason(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}

pub(super) fn installed(dir: &std::path::Path, spawn: Spawn) -> Arc<PersonalOps> {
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
    let (home, _) = personal::load(
        &BotStore::open(&r.0).expect("store"),
        &r.0,
        "Personal",
        "assistant",
    )
    .expect("load");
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
    assert_eq!(again.reconcile().expect("reconcile"), 1);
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
    let path = r.0.join("bots/homes/personal/assistant/bot.toml");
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
    let path = r.0.join("bots/homes/personal/assistant/memory/USER.md");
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

fn personal_cards(tag: &str) -> crate::setup_testkit::Cards {
    let cards = crate::setup_testkit::cards(tag);
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    cards
}

fn allow(
    ops: &Arc<PersonalOps>,
    consent: &crate::consent_ops::ConsentOps,
    opened: &Value,
) -> Result<Value, ApiError> {
    let id = opened["request"]["id"]
        .as_str()
        .expect("card id")
        .to_string();
    let row = consent.get_row(&id).expect("row");
    assert_eq!(row.kind, BOT_CHANGE);
    let op = row.change["apply"]["op"].as_str().expect("op").to_string();
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    assert!(ops.claims(&op, &args));
    let inner = ops.clone();
    let run_op = op.clone();
    let the_app = crate::consent_testkit::app_caller();
    ops.apply(&the_app, &op, &args, &move |a| {
        inner.call(&crate::consent_testkit::app_caller(), &run_op, a)
    })
}

#[test]
fn an_agents_say_waits_for_a_card_and_the_turn_records_the_agent() {
    let r = root();
    let cards = personal_cards("personal-say");
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "Plan my week"}),
        )
        .expect("card");
    assert_eq!(opened["state"], "waiting");
    let turns = ops
        .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
        .expect("turns");
    assert_eq!(turns["turns"].as_array().map(Vec::len), Some(0));
    let done = allow(&ops, &cards.consent, &opened).expect("allowed");
    assert_eq!(done["turn"]["text"], "Plan my week");
    assert_eq!(jobs.lock().expect("jobs").len(), 1);
    let path = notchling_engine::bots::personal::turns::conversation_path(
        &r.0,
        &personal::load(
            &BotStore::open(&r.0).expect("store"),
            &r.0,
            PERSONAL_ID,
            "assistant",
        )
        .expect("load")
        .0,
    );
    let log = std::fs::read_to_string(path).expect("log");
    assert!(log.contains("\"initiator\":\"agent\""));
    let again = allow(&ops, &cards.consent, &opened);
    assert!(again.is_err());
}

#[test]
fn an_agent_needs_the_consent_service_to_say_or_remember() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    for op in [ops::BOTS_SAY, ops::BOTS_MEMORY_PROPOSE] {
        let e = ops
            .call(
                &agent(),
                op,
                &json!({"bot": "assistant", "text": "Likes tea"}),
            )
            .expect_err(op);
        assert_eq!(reason(&e), Some("needs_consent"), "{op}");
    }
}

#[test]
fn an_agents_memory_proposal_raises_a_card_needs_the_switch_and_is_bounded() {
    let r = root();
    let cards = personal_cards("personal-remember");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_PROPOSE,
            &json!({"bot": "assistant", "text": "The owner likes green tea"}),
        )
        .expect("propose");
    assert_eq!(opened["applied"], false);
    assert_eq!(opened["card"]["state"], "waiting");
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["applied"], true);
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["entries"][0]["text"], "The owner likes green tea");
    assert_eq!(got["entries"][0]["from"], "bot");
    assert_eq!(got["staged"].as_array().map(Vec::len), Some(0));
    let mut opened = 0;
    let refusal = (1..=CARDS_PER_DAY + 1)
        .find_map(|i| {
            match ops.call(
                &agent(),
                ops::BOTS_MEMORY_PROPOSE,
                &json!({"bot": "assistant", "text": format!("Fact {i}")}),
            ) {
                Ok(_) => {
                    opened += 1;
                    None
                }
                Err(e) => Some(e),
            }
        })
        .expect("bounded");
    assert!(matches!(reason(&refusal), Some("cap") | Some("busy")));
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["staged"].as_array().map(Vec::len), Some(opened));
    for _ in 0..CARDS_PER_DAY {
        ops.take_quota("parent", BotChangeAction::Say)
            .expect("within the quota");
    }
    let e = ops
        .take_quota("parent", BotChangeAction::Say)
        .expect_err("quota");
    assert_eq!(reason(&e), Some("cap"));
    let off = ops_on(&r.0, false, held().0);
    off.bind_consent(cards.consent.clone());
    let e = off
        .call(
            &agent(),
            ops::BOTS_MEMORY_PROPOSE,
            &json!({"bot": "assistant", "text": "Likes coffee"}),
        )
        .expect_err("off");
    assert_ne!(reason(&e), Some("needs_consent"));
}

#[test]
fn a_foreign_line_stays_listed_after_say_until_the_owner_clears_it() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let path = r.0.join("bots/homes/personal/assistant/memory/MEMORY.md");
    std::fs::write(&path, "- Planted (from: owner)\n").expect("plant");
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "hi"}),
    )
    .expect("say");
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["foreign"], json!(["- Planted (from: owner)"]));
    ops.call(
        &app(),
        ops::BOTS_MEMORY_UNDO,
        &json!({"bot": "assistant", "clearForeign": true}),
    )
    .expect("clear");
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["foreign"], json!([]));
}

#[test]
fn concurrent_memory_writes_keep_every_entry() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let ops = ops.clone();
            std::thread::spawn(move || {
                ops.call(
                    &app(),
                    ops::BOTS_MEMORY_PROPOSE,
                    &json!({"bot": "assistant", "text": format!("Fact number {i}")}),
                )
                .expect("propose");
            })
        })
        .collect();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    for t in threads {
        while !t.is_finished() {
            assert!(std::time::Instant::now() < deadline, "writes hung");
            std::thread::yield_now();
        }
        t.join().expect("join");
    }
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["staged"].as_array().map(Vec::len), Some(8));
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
    for op in [ops::BOTS_TURNS, ops::BOTS_PERSONAL_LIST] {
        let e = ops
            .call(&agent(), op, &json!({"bot": "assistant"}))
            .expect_err("no organization");
        assert_eq!(reason(&e), Some("no_organization"), "{op}");
    }
    *org.lock().expect("org") = Some("personal".into());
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
    *org.lock().expect("org") = Some("work".into());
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

#[test]
fn a_retried_proposal_with_its_key_gets_the_same_card_and_the_card_shows_all_the_text() {
    let r = root();
    let cards = personal_cards("personal-retry");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let args =
        json!({"bot": "assistant", "text": "The owner likes green tea", "consent": {"key": "k1"}});
    let first = ops
        .call(&agent(), ops::BOTS_MEMORY_PROPOSE, &args)
        .expect("first");
    let again = ops
        .call(&agent(), ops::BOTS_MEMORY_PROPOSE, &args)
        .expect("again");
    assert_eq!(
        first["card"]["request"]["id"],
        again["card"]["request"]["id"]
    );
    assert_eq!(first["staged"], again["staged"]);
    let other = json!({"bot": "assistant", "text": "Something else", "consent": {"key": "k1"}});
    let e = ops
        .call(&agent(), ops::BOTS_MEMORY_PROPOSE, &other)
        .expect_err("reused");
    assert_eq!(reason(&e), Some("key_reused"));
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["staged"].as_array().map(Vec::len), Some(1));
    let long = "word ".repeat(600);
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": long}),
        )
        .expect("say card");
    let id = opened["request"]["id"].as_str().expect("id");
    let row = cards.consent.get_row(id).expect("row");
    assert_eq!(row.facts[0]["args"]["text"], json!(long.trim_end()));
    let e = ops
        .call(
            &agent(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "x".repeat(4_001)}),
        )
        .expect_err("too long");
    assert_eq!(reason(&e), Some("too_long"));
}

#[test]
fn a_denied_note_is_swept_and_the_owner_may_drop_a_staged_one() {
    let r = root();
    let cards = personal_cards("personal-sweep");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_PROPOSE,
            &json!({"bot": "assistant", "text": "Likes coffee"}),
        )
        .expect("propose");
    let id = opened["card"]["request"]["id"].as_str().expect("id");
    assert!(cards.consent.deny_by_app(id));
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["staged"], json!([]));
    let staged = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_PROPOSE,
            &json!({"bot": "assistant", "text": "Likes tea", "tainted": true}),
        )
        .expect("stage");
    let entry = staged["staged"].as_str().expect("entry").to_string();
    let dropped = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_UNDO,
            &json!({"bot": "assistant", "drop": entry}),
        )
        .expect("drop");
    assert_eq!(dropped["dropped"], true);
    let got = ops
        .call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect("get");
    assert_eq!(got["staged"], json!([]));
}

#[test]
fn a_consent_store_error_keeps_staged_notes_and_fails_the_read() {
    let r = root();
    let db = r.0.join("consent-db");
    let at = db.clone();
    let cards = crate::setup_testkit::cards_over("personal-sweep-error", move |_| {
        notchling_engine::consent::ConsentStore::open(&at).expect("consent store")
    });
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.call(
        &agent(),
        ops::BOTS_MEMORY_PROPOSE,
        &json!({"bot": "assistant", "text": "Likes coffee"}),
    )
    .expect("propose");
    rusqlite::Connection::open(db.join(notchling_engine::store::DB_NAME))
        .expect("second connection")
        .execute_batch("DROP TABLE consents")
        .expect("break the consent store");
    ops.call(&app(), ops::BOTS_MEMORY_GET, &json!({"bot": "assistant"}))
        .expect_err("store error");
    let (home, _) = personal::load(&ops.store, &r.0, PERSONAL_ID, "assistant").expect("load");
    let mem = Memory::open(&r.0, &home, Default::default()).expect("memory");
    assert_eq!(mem.store.staged.len(), 1);
}

#[test]
fn a_broken_row_is_listed_apart_and_removed_through_a_card() {
    let r = root();
    let cards = personal_cards("personal-remove");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.store
        .save_personal(PERSONAL_ID, "helper", &personal::BotState::default())
        .expect("broken row");
    rusqlite::Connection::open(r.0.join(notchling_engine::store::DB_NAME))
        .expect("second connection")
        .execute_batch("UPDATE bot_personal SET installed_ms = 'x' WHERE bot = 'helper'")
        .expect("unreadable row");
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(listed["bots"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["broken"][0]["bot"], "helper");
    assert_eq!(listed["broken"][0]["reason"], "io");
    assert_eq!(ops.reconcile().expect("reconcile"), 0);
    let mine = ops
        .call(&agent(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("agent list");
    assert_eq!(mine["broken"][0]["bot"], "helper");

    let e = ops
        .call(
            &app(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "assistant"}),
        )
        .expect_err("healthy");
    assert_eq!(reason(&e), Some("bot_not_broken"));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "helper"}),
        )
        .expect("card");
    assert_eq!(
        ops.call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
            .expect("list")["broken"][0]["bot"],
        "helper"
    );
    allow(&ops, &cards.consent, &opened).expect("applied");
    assert_eq!(
        ops.store
            .load_personal(PERSONAL_ID, "helper")
            .expect("load"),
        None
    );
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(listed["broken"], json!([]));
    assert_eq!(listed["bots"].as_array().map(Vec::len), Some(1));
}

#[test]
fn install_waits_for_the_bot_lock() {
    let r = root();
    let (spawn, _) = held();
    let ops = ops_on(&r.0, true, spawn);
    let home = personal::home_for(&r.0, PERSONAL_ID, "assistant").expect("home");
    let lock = ops.lock_of(&home).expect("lock");
    let held_lock = lock.lock().expect("held");
    let (tx, rx) = std::sync::mpsc::channel();
    let racer = ops.clone();
    std::thread::spawn(move || {
        let _ = tx.send(racer.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({})));
    });
    assert!(rx
        .recv_timeout(std::time::Duration::from_millis(300))
        .is_err());
    drop(held_lock);
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .expect("finished")
        .expect("installed");
}

#[test]
fn an_existing_home_is_adopted_only_when_asked() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.store
        .remove_personal(PERSONAL_ID, "assistant")
        .expect("lose the row");
    let e = ops
        .call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
        .expect_err("refused");
    assert_eq!(reason(&e), Some("home_exists"));
    let out = ops
        .call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({"adopt": true}))
        .expect("adopted");
    assert_eq!(out["adopted"], true);
    ops.store
        .remove_personal(PERSONAL_ID, "assistant")
        .expect("lose the row again");
    let home = personal::home_for(&r.0, PERSONAL_ID, "assistant").expect("home");
    std::fs::remove_file(home.file("SOUL.md")).expect("no soul");
    let e = ops
        .call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({"adopt": true}))
        .expect_err("not a whole home");
    assert_eq!(reason(&e), Some("home_invalid"));
    assert!(e.message.contains("SOUL.md"), "{}", e.message);
    std::fs::remove_dir_all(home.root()).expect("no home");
    let out = ops
        .call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({"adopt": true}))
        .expect("fresh");
    assert_eq!(out["adopted"], false);
}

#[test]
fn an_agents_remove_needs_a_broken_bot_before_a_card() {
    let r = root();
    let cards = personal_cards("personal-remove-checks");
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let e = ops
        .call(
            &agent(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "Delete everything now"}),
        )
        .expect_err("not listed");
    assert_eq!(reason(&e), Some("bot_not_found"));
    let e = ops
        .call(
            &agent(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "assistant"}),
        )
        .expect_err("healthy");
    assert_eq!(reason(&e), Some("bot_not_broken"));
    let e = ops
        .call(
            &agent(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "nobody"}),
        )
        .expect_err("unknown");
    assert_eq!(reason(&e), Some("bot_not_found"));
}

#[test]
fn the_apps_remove_maps_the_organization_like_every_op() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    std::fs::remove_dir_all(
        personal::home_for(&r.0, PERSONAL_ID, "assistant")
            .expect("home")
            .root(),
    )
    .expect("folder gone");
    let out = ops
        .call(
            &app(),
            ops::BOTS_PERSONAL_REMOVE,
            &json!({"bot": "assistant", "organization": "Personal"}),
        )
        .expect("removed");
    assert_eq!(out["organization"], PERSONAL_ID);
    assert_eq!(
        ops.store
            .load_personal(PERSONAL_ID, "assistant")
            .expect("load"),
        None
    );
}

#[test]
#[cfg(unix)]
fn the_start_up_pass_sweeps_old_staging_folders() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let staged = personal::home_for(&r.0, PERSONAL_ID, "assistant")
        .expect("home")
        .staged();
    staged.lay_out().expect("left by a crash");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7_200);
    std::fs::File::open(staged.root())
        .expect("open folder")
        .set_modified(old)
        .expect("age it");
    use std::os::unix::fs::PermissionsExt;
    let locked = staged.root().parent().expect("org").with_file_name("acme");
    std::fs::create_dir_all(&locked).expect("other org");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("lock");
    let done = ops.reconcile();
    let listed = ops.call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}));
    ops.store
        .remove_personal(PERSONAL_ID, "assistant")
        .expect("lose the row");
    let reinstalled = ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({"adopt": true}));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("unlock");
    done.expect("reconcile goes on past a sweep error");
    assert_eq!(
        listed.expect("list")["sweepErrors"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    reinstalled.expect("install goes on past a sweep error");
    assert!(!staged.root().exists());
}

#[path = "bots_personal_more_tests.rs"]
mod more_tests;

#[path = "bots_personal_routines_tests.rs"]
mod routines_tests;

#[path = "bots_personal_actions_tests.rs"]
mod actions_tests;
#[path = "bots_personal_media_tests.rs"]
mod media_tests;
#[path = "bots_personal_publish_tests.rs"]
mod publish_tests;
#[path = "bots_personal_reach_tests.rs"]
mod reach_tests;
#[path = "bots_personal_recall_tests.rs"]
mod recall_tests;
#[path = "bots_personal_review_tests.rs"]
mod review_tests;
