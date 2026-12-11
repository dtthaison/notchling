use super::*;

fn mine(dir: &std::path::Path) -> Arc<PersonalOps> {
    let (spawn, _) = held();
    let ops = installed(dir, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops
}

#[test]
fn reminders_are_added_listed_and_cancelled_by_an_agent_and_refused_in_the_past() {
    let r = root();
    let ops = mine(&r.0);
    let added = ops
        .call(
            &agent(),
            ops::BOTS_REMINDER_ADD,
            &json!({"bot": "assistant", "text": "Call the bank", "at": 5_000}),
        )
        .expect("add");
    let id = added["reminder"]["id"].as_str().expect("id").to_string();
    let list = ops
        .call(&agent(), ops::BOTS_REMINDERS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(list["reminders"][0]["text"], "Call the bank");
    let past = ops
        .call(
            &agent(),
            ops::BOTS_REMINDER_ADD,
            &json!({"bot": "assistant", "text": "Late", "at": 10}),
        )
        .expect_err("past");
    assert_eq!(reason(&past), Some("reminder_past"));
    assert_eq!(
        past.message,
        notchling_locale::bots::assistant_reminder_past()
    );
    ops.call(
        &agent(),
        ops::BOTS_REMINDER_CANCEL,
        &json!({"bot": "assistant", "id": id}),
    )
    .expect("cancel");
    let again = ops
        .call(
            &agent(),
            ops::BOTS_REMINDER_CANCEL,
            &json!({"bot": "assistant", "id": id}),
        )
        .expect_err("twice");
    assert_eq!(reason(&again), Some("reminder_not_found"));
}

#[test]
fn routines_list_reads_the_definition_and_only_the_owner_turns_one_on() {
    let r = root();
    let ops = mine(&r.0);
    let list = ops
        .call(&agent(), ops::BOTS_ROUTINES, &json!({"bot": "assistant"}))
        .expect("routines");
    assert_eq!(list["routines"], json!([]));
    assert_eq!(list["wantsAwake"], false);
    let on = ops
        .call(
            &agent(),
            ops::BOTS_ROUTINE_SET,
            &json!({"bot": "assistant", "id": "morning", "on": true}),
        )
        .expect_err("agent");
    assert_eq!(reason(&on), Some("routine_not_found"));
    let missing = ops
        .call(
            &app(),
            ops::BOTS_ROUTINE_SET,
            &json!({"bot": "assistant", "id": "morning", "on": true}),
        )
        .expect_err("missing");
    assert_eq!(reason(&missing), Some("routine_not_found"));
}

#[test]
fn the_digest_counts_a_quiet_day_and_refuses_a_bad_day() {
    let r = root();
    let ops = mine(&r.0);
    let d = ops
        .call(&agent(), ops::BOTS_DIGEST, &json!({"bot": "assistant"}))
        .expect("digest");
    assert_eq!(d["routinesStarted"], 0);
    assert_eq!(d["routinesDropped"], json!([]));
    assert_eq!(d["worthANotice"], false);
    let bad = ops
        .call(
            &agent(),
            ops::BOTS_DIGEST,
            &json!({"bot": "assistant", "day": "yesterday"}),
        )
        .expect_err("bad day");
    assert_eq!(reason(&bad), Some("bad_day"));
}

#[test]
fn an_unknown_episode_is_not_found() {
    let r = root();
    let ops = mine(&r.0);
    let list = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_EPISODES,
            &json!({"bot": "assistant"}),
        )
        .expect("episodes");
    assert_eq!(list["episodes"], json!([]));
    let e = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_EPISODE_GET,
            &json!({"bot": "assistant", "id": "chat-t1"}),
        )
        .expect_err("none");
    assert_eq!(reason(&e), Some("episode_not_found"));
}

#[test]
fn a_new_chat_writes_one_episode_for_the_conversation_before_it() {
    let r = root();
    let ops = mine(&r.0);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted { session: None },
        BrainEvent::Text("Hi.".into()),
        BrainEvent::Done,
    ]])));
    let bot = json!({"bot": "assistant"});
    let said = json!({"bot": "assistant", "text": "hello there", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &said).expect("say");
    let first = ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("new");
    assert_eq!(first["episodes"], 1);
    let second = ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("again");
    assert_eq!(second["episodes"], 0);
    let list = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODES, &bot)
        .expect("episodes");
    assert_eq!(list["episodes"][0]["title"], "- hello there → Hi.");
    let id = list["episodes"][0]["id"].as_str().expect("id").to_string();
    let one = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_EPISODE_GET,
            &json!({"bot": "assistant", "id": id}),
        )
        .expect("get");
    assert_eq!(one["episode"]["marks"], json!([]));
    let forget = json!({"bot": "assistant", "id": id});
    let cards = personal_cards("personal-episode-forget");
    ops.bind_consent(cards.consent.clone());
    let opened = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODE_FORGET, &forget)
        .expect("card");
    assert_eq!(opened["applied"], false);
    let still = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODES, &bot)
        .expect("episodes");
    assert_eq!(still["episodes"].as_array().map(Vec::len), Some(1));
    let gone = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(gone["turnsForgotten"], 1);
    let turns = ops.call(&app(), ops::BOTS_TURNS, &bot).expect("turns");
    assert_eq!(turns["turns"], json!([]));
    let after = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODES, &bot)
        .expect("episodes");
    assert_eq!(after["episodes"], json!([]));
    let again = ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("new");
    assert_eq!(again["episodes"], 0);
}

#[test]
fn an_agent_turning_a_routine_on_raises_a_card_and_only_allow_turns_it_on() {
    let r = root();
    let ops = mine(&r.0);
    let cards = personal_cards("personal-routine-on");
    ops.bind_consent(cards.consent.clone());
    let def =
        r.0.join("bots")
            .join("homes")
            .join("personal")
            .join("assistant")
            .join("bot.toml");
    let text = std::fs::read_to_string(&def).expect("def");
    std::fs::write(
        &def,
        format!("{text}\n[[triggers]]\nid = \"morning\"\ncron = \"0 7 * * *\"\n"),
    )
    .expect("write def");
    let set = json!({"bot": "assistant", "id": "morning", "on": true});
    let opened = ops
        .call(&agent(), ops::BOTS_ROUTINE_SET, &set)
        .expect("card");
    assert_eq!(opened["applied"], false);
    let on = |ops: &Arc<PersonalOps>| {
        ops.call(&app(), ops::BOTS_ROUTINES, &json!({"bot": "assistant"}))
            .expect("routines")["routines"][0]["on"]
            .clone()
    };
    assert_eq!(on(&ops), json!(false));
    let done = allow(&ops, &cards.consent, &opened["card"]).expect("allowed");
    assert_eq!(done["on"], true);
    assert_eq!(on(&ops), json!(true));
}

#[test]
fn a_chat_whose_brain_read_the_web_leaves_a_tainted_episode() {
    chat_marks(Arc::new(|_root: &std::path::Path, session: &str| {
        (session == "s9").then(|| vec!["https://example.com/p".to_string()])
    }));
}

#[test]
fn a_chat_whose_transcript_cannot_be_read_is_tainted_to_be_safe() {
    chat_marks(Arc::new(|_root: &std::path::Path, _session: &str| None));
}

fn chat_marks(reader: crate::bots_personal_ops::runner::Fetched) {
    let r = root();
    let ops = mine(&r.0);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Accepted {
            session: Some("s9".into()),
        },
        BrainEvent::Text("It says hello.".into()),
        BrainEvent::Done,
    ]])));
    ops.bind_fetched(reader);
    let bot = json!({"bot": "assistant"});
    let said = json!({"bot": "assistant", "text": "read this page", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &said).expect("say");
    ops.call(&app(), ops::BOTS_CHAT_NEW, &bot).expect("new");
    let list = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODES, &bot)
        .expect("episodes");
    let id = list["episodes"][0]["id"].as_str().expect("id").to_string();
    let one = ops
        .call(
            &agent(),
            ops::BOTS_MEMORY_EPISODE_GET,
            &json!({"bot": "assistant", "id": id}),
        )
        .expect("get");
    assert_eq!(one["episode"]["marks"], json!(["tainted"]));
}
