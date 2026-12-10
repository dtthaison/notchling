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
    assert_eq!(reason(&on), Some("owner_turns_on"));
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
    let refused = ops
        .call(&agent(), ops::BOTS_MEMORY_EPISODE_FORGET, &forget)
        .expect_err("agent");
    assert_eq!(reason(&refused), Some("owner_forgets"));
    let gone = ops
        .call(&app(), ops::BOTS_MEMORY_EPISODE_FORGET, &forget)
        .expect("forget");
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
