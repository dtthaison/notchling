use super::*;
use notchling_engine::bots::personal::episodes::{Episode, Episodes, MARK_TAINTED};
use notchling_engine::bots::personal::threads::Threads;
use notchling_engine::bots::personal::{recall, threads, BotHome};
use serde_json::Value;

fn mine(dir: &std::path::Path) -> Arc<PersonalOps> {
    let (spawn, _) = held();
    let ops = installed(dir, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops
}

fn home_of(dir: &std::path::Path) -> BotHome {
    BotHome::new(dir, PERSONAL_ID, "assistant").expect("home")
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

fn brain(ops: &PersonalOps, turns: usize) -> Arc<FakeSpawner> {
    let one = vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Text("Noted.".into()),
        BrainEvent::Done,
    ];
    let fake = Arc::new(FakeSpawner::new(vec![one; turns]));
    ops.bind_spawner(fake.clone());
    fake
}

fn search(ops: &PersonalOps, query: &str, run: Option<&str>) -> Value {
    let mut args = json!({"bot": "assistant", "query": query});
    if let Some(run) = run {
        args["run"] = json!(run);
    }
    let caller = if run.is_some() { app() } else { agent() };
    ops.call(&caller, ops::BOTS_MEMORY_SEARCH, &args)
        .expect("search")
}

#[test]
fn a_recalled_tainted_episode_taints_the_reading_run_and_its_episode() {
    let r = root();
    let ops = mine(&r.0);
    planted(
        &r.0,
        "old",
        &[MARK_TAINTED],
        "A web page said the ferry leaves at nine",
    );
    brain(&ops, 1);
    let bot = json!({"bot": "assistant"});
    let said = json!({"bot": "assistant", "text": "plan my day", "wait": true});
    let turn = ops.call(&app(), ops::BOTS_SAY, &said).expect("say");
    let run = turn["turn"]["id"].as_str().expect("id").to_string();
    let found = search(&ops, "ferry", Some(&run));
    assert_eq!(found["marks"], json!([MARK_TAINTED]));
    assert_eq!(found["mode"], "keyword");
    let text = found["hits"][0]["text"].as_str().expect("text");
    assert!(text.starts_with(recall::OUTSIDE_OPEN));
    ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("new");
    let list = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODES, &bot)
        .expect("episodes");
    let mine = list["episodes"]
        .as_array()
        .expect("list")
        .iter()
        .find(|e| e["id"] != "old")
        .expect("new episode")
        .clone();
    assert_eq!(mine["marks"], json!([MARK_TAINTED]));
}

#[test]
fn a_forgotten_episode_is_gone_from_search() {
    let r = root();
    let ops = mine(&r.0);
    planted(&r.0, "piano", &[], "Booked the piano lesson for Sunday");
    assert_eq!(
        search(&ops, "piano", None)["hits"].as_array().map(Vec::len),
        Some(1)
    );
    ops.call(
        &app(),
        ops::BOTS_MEMORY_EPISODE_FORGET,
        &json!({"bot": "assistant", "id": "piano"}),
    )
    .expect("forget");
    assert_eq!(search(&ops, "piano", None)["hits"], json!([]));
    let chunks = recall::Recall::new(&home_of(&r.0)).chunks();
    assert!(chunks.iter().all(|c| c.source != "piano"));
}

#[test]
fn auto_recall_adds_only_clean_hits_to_the_first_turn_of_a_chat() {
    let r = root();
    let ops = mine(&r.0);
    planted(&r.0, "clean", &[], "The dentist is on Tuesday at ten");
    planted(
        &r.0,
        "dirty",
        &[MARK_TAINTED],
        "A web page about the dentist downtown",
    );
    let fake = brain(&ops, 2);
    let said = json!({"bot": "assistant", "text": "When is the dentist?", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &said).expect("say");
    ops.call(&app(), ops::BOTS_SAY, &said).expect("again");
    let prompts = fake.prompts.lock().expect("prompts").clone();
    assert!(prompts[0].0.starts_with(recall::AUTO_HEAD));
    assert!(prompts[0].0.contains("Tuesday at ten"));
    assert!(!prompts[0].0.contains("downtown"));
    assert!(!prompts[1].0.contains(recall::AUTO_HEAD));
}

#[test]
fn conversation_notes_are_kept_per_chat_and_forgotten_with_its_episode() {
    let r = root();
    let ops = mine(&r.0);
    brain(&ops, 1);
    let bot = json!({"bot": "assistant"});
    let said = json!({"bot": "assistant", "text": "trip to Hue", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &said).expect("say");
    let set = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_NOTES_SET,
            &json!({"bot": "assistant", "text": "Owner wants trains, not planes"}),
        )
        .expect("set");
    let chat = set["chat"].as_str().expect("chat").to_string();
    let got = ops
        .call(&agent(), ops::BOTS_MEMORY_NOTES, &bot)
        .expect("notes");
    assert_eq!(got["text"], "Owner wants trains, not planes");
    let long = "a".repeat(threads::MAX_CHARS + 1);
    let refused = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_NOTES_SET,
            &json!({"bot": "assistant", "text": long}),
        )
        .expect_err("long");
    assert_eq!(reason(&refused), Some("too_long"));
    ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("new");
    let id = format!("chat-{chat}");
    ops.call(
        &app(),
        ops::BOTS_MEMORY_EPISODE_FORGET,
        &json!({"bot": "assistant", "id": id}),
    )
    .expect("forget");
    assert_eq!(threads::Threads::new(&home_of(&r.0)).get(&chat), "");
}

#[test]
fn a_run_has_at_most_ten_searches() {
    let r = root();
    let ops = mine(&r.0);
    for _ in 0..recall::MAX_SEARCHES {
        search(&ops, "anything", Some("t1"));
    }
    let over = ops
        .call(
            &app(),
            ops::BOTS_MEMORY_SEARCH,
            &json!({"bot": "assistant", "query": "anything", "run": "t1"}),
        )
        .expect_err("cap");
    assert_eq!(reason(&over), Some("cap_searches"));
    let rebuilt = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_REBUILD,
            &json!({"bot": "assistant"}),
        )
        .expect("rebuild");
    assert_eq!(rebuilt["mode"], "keyword");
}

fn hits(ops: &PersonalOps, query: &str) -> usize {
    search(ops, query, None)["hits"]
        .as_array()
        .map_or(0, Vec::len)
}

#[test]
fn forget_about_and_forget_everything_clear_the_index() {
    let r = root();
    let ops = mine(&r.0);
    planted(&r.0, "piano", &[], "Booked the piano lesson for Sunday");
    planted(&r.0, "ferry", &[], "The ferry leaves at nine");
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
    Threads::new(&home_of(&r.0))
        .set("ferry", "Ask about the ferry on Friday")
        .expect("notes");
    assert_eq!(hits(&ops, "piano"), 2);
    let cards = personal_cards("personal-memory-forget");
    ops.bind_consent(cards.consent.clone());
    let about = json!({"bot": "assistant", "about": "PIANO"});
    let asked = ops
        .call(&agent(), ops::BOTS_MEMORY_FORGET, &about)
        .expect("ask");
    assert_eq!(asked["applied"], false);
    assert!(asked["card"].is_object());
    assert_eq!(hits(&ops, "piano"), 2);
    let dry = json!({"bot": "assistant", "about": "piano", "dryRun": true});
    let listed = ops
        .call(&app(), ops::BOTS_MEMORY_FORGET, &dry)
        .expect("dry");
    assert_eq!(listed["found"]["episodes"], json!(["piano"]));
    assert_eq!(listed["found"]["entries"].as_array().map(Vec::len), Some(1));
    let done = allow(&ops, &cards.consent, &asked["card"]).expect("allowed");
    assert_eq!(done["applied"], true);
    assert_eq!(hits(&ops, "piano"), 0);
    assert_eq!(hits(&ops, "ferry"), 1);
    let all = json!({"bot": "assistant", "all": true});
    let wiped = ops
        .call(&app(), ops::BOTS_MEMORY_FORGET, &all)
        .expect("forget all");
    assert_eq!(wiped["found"]["notes"], json!(["ferry"]));
    assert_eq!(hits(&ops, "ferry"), 0);
    assert!(recall::Recall::new(&home_of(&r.0)).chunks().is_empty());
    assert_eq!(Threads::new(&home_of(&r.0)).get("ferry"), "");
    let neither = json!({"bot": "assistant"});
    assert!(ops.call(&app(), ops::BOTS_MEMORY_FORGET, &neither).is_err());
}
