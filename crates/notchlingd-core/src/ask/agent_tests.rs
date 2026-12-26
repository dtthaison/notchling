use crate::agent_cards::tests::{world, World};
use crate::agent_runner::tests::until;
use crate::ask_testkit::person;
use notchling_engine::ask::AskState;
use notchling_local_api::{ops, topics};
use serde_json::{json, Value};

fn ask(w: &World, rpc: &str, options: Value) {
    w.host().push(
        &json!({"jsonrpc": "2.0", "id": rpc, "method": "_notchling/ask",
        "params": {"question": "Which file?", "options": options}}),
    );
    until("the ask row", || w.ask.store.list(None).unwrap().len() == 1);
}

fn reply(w: &World, rpc: &str) -> Vec<Value> {
    w.host()
        .written()
        .into_iter()
        .filter(|m| m["id"] == rpc && m.get("method").is_none())
        .collect()
}

#[test]
fn an_ask_from_the_host_is_an_ask_row_with_the_session_as_asker() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let list = person(&w.ask, ops::ASK_LIST, json!({})).unwrap();
    let row = &list.as_array().unwrap()[0];
    assert_eq!(row["session"], w.id);
    assert_eq!(row["question"], "Which file?");
    assert_eq!(row["choices"], json!(["a.rs", "b.rs"]));
    assert_eq!(row["state"], "open");
    assert_eq!(row["asker"], "main");
    assert!(!w.ask.room.named(topics::ASK_CHANGED).is_empty());
}

#[test]
fn an_answer_reaches_the_host_and_the_row_is_delivered() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let id = w.ask.store.list(None).unwrap()[0].id.clone();
    person(&w.ask, ops::ASK_ANSWER, json!({"id": id, "choice": 2})).unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "b.rs"}));
    assert_eq!(
        w.ask.store.get(&id).unwrap().unwrap().state,
        AskState::Delivered
    );
}

#[test]
fn a_typed_answer_to_an_ask_without_choices_reaches_the_host() {
    let w = world();
    ask(&w, "q1", json!([]));
    let id = w.ask.store.list(None).unwrap()[0].id.clone();
    assert!(w.ask.store.get(&id).unwrap().unwrap().choices.is_none());
    person(&w.ask, ops::ASK_ANSWER, json!({"id": id, "text": "c.rs"})).unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "c.rs"}));
}

#[test]
fn dismissing_the_row_answers_the_host_with_nothing() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let id = w.ask.store.list(None).unwrap()[0].id.clone();
    person(&w.ask, ops::ASK_DISMISS, json!({"id": id})).unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({}));
}

#[test]
fn the_end_of_the_turn_withdraws_the_row() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let id = w.ask.store.list(None).unwrap()[0].id.clone();
    let prompt = w.host().requests("session/prompt").pop().unwrap();
    w.host()
        .push(&json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
    until("the row is withdrawn", || {
        w.ask.store.get(&id).unwrap().unwrap().state == AskState::Gone
    });
}

#[test]
fn session_choose_reads_and_answers_the_ask_through_its_card() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let question = w.call(ops::SESSION_QUESTION, json!({"id": w.id})).unwrap();
    assert_eq!(question["items"][0]["options"], json!(["a.rs", "b.rs"]));
    let named = json!({"id": w.id, "answers": [[1]], "askId": question["askId"]});
    w.call(ops::SESSION_ANSWER, named.clone()).unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "a.rs"}));
    let e = w.call(ops::SESSION_ANSWER, named).unwrap_err();
    assert_eq!(e.message, crate::agent_cards::ALREADY);
}

#[test]
fn an_answer_that_names_no_ask_answers_nothing() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    for args in [
        json!({"id": w.id, "answers": [[1]]}),
        json!({"id": w.id, "answers": ["a.rs"], "askId": null}),
    ] {
        let e = w.call(ops::SESSION_ANSWER, args).unwrap_err();
        assert_eq!(e.data.as_ref().unwrap()["reason"], "no_prompt_id");
        assert!(e.message.contains("session.question"), "{}", e.message);
    }
    assert!(reply(&w, "q1").is_empty());
}

#[test]
fn an_answer_that_names_another_ask_answers_nothing() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let question = w.call(ops::SESSION_QUESTION, json!({"id": w.id})).unwrap();
    let e = w
        .call(
            ops::SESSION_ANSWER,
            json!({"id": w.id, "answers": [[1]], "askId": "earlier"}),
        )
        .unwrap_err();
    assert_eq!(e.message, crate::agent_cards::ALREADY);
    assert_eq!(e.data.as_ref().unwrap()["reason"], "already_answered");
    assert!(reply(&w, "q1").is_empty());
    w.call(
        ops::SESSION_ANSWER,
        json!({"id": w.id, "answers": [[2]], "askId": question["askId"]}),
    )
    .unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "b.rs"}));
}

#[test]
fn a_repeated_ask_with_the_same_rpc_id_makes_one_row() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let key = w.ask.store.list(None).unwrap().remove(0).key;
    let asked = super::rpc_of(&key).unwrap();
    assert!(asked.starts_with("q1~"));
    let desk: &dyn crate::agent_cards::AskDesk = &*w.ask.ops;
    desk.raise(
        w.id.trim_start_matches("notchling:"),
        asked,
        "Which file?",
        &[],
        "",
    );
    assert_eq!(w.ask.store.list(None).unwrap().len(), 1);
}

fn desk(w: &World) -> &dyn crate::agent_cards::AskDesk {
    &*w.ask.ops
}

fn states(w: &World) -> Vec<(String, AskState)> {
    w.ask
        .store
        .list(None)
        .unwrap()
        .into_iter()
        .map(|row| (row.session, row.state))
        .collect()
}

#[test]
fn two_sessions_using_the_same_rpc_id_each_get_a_row_and_withdraw_their_own() {
    let w = world();
    desk(&w).raise("a", "1", "Which file?", &[], "");
    desk(&w).raise("b", "1", "Which dir?", &[], "");
    assert_eq!(w.ask.store.list(None).unwrap().len(), 2);
    desk(&w).withdraw("b", "1");
    let rows = w.ask.store.list(None).unwrap();
    let of = |s: &str| rows.iter().find(|r| r.session == format!("notchling:{s}"));
    assert_eq!(of("a").unwrap().state, AskState::Open);
    assert_eq!(of("b").unwrap().state, AskState::Gone);
}

#[test]
fn a_session_reusing_an_rpc_id_after_its_row_closed_gets_a_new_row() {
    let w = world();
    desk(&w).raise("a", "1", "First?", &[], "");
    desk(&w).withdraw("a", "1");
    desk(&w).raise("a", "1", "Second?", &[], "");
    let rows = w.ask.store.list(None).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].state, AskState::Gone);
    assert_eq!(rows[1].state, AskState::Open);
    assert_eq!(rows[1].question, "Second?");
    desk(&w).withdraw("a", "1");
    assert_eq!(states(&w)[1].1, AskState::Gone);
}

#[test]
fn an_answer_reaches_the_right_host_when_rpc_ids_collide() {
    let w = world();
    desk(&w).raise("other", "q1", "Elsewhere?", &[], "");
    ask_second(&w, "q1");
    let mine = w
        .ask
        .store
        .list(Some(&w.id))
        .unwrap()
        .pop()
        .expect("the row of the hosted session");
    person(
        &w.ask,
        ops::ASK_ANSWER,
        json!({"id": mine.id, "text": "x.rs"}),
    )
    .unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "x.rs"}));
}

fn ask_second(w: &World, rpc: &str) {
    w.host().push(
        &json!({"jsonrpc": "2.0", "id": rpc, "method": "_notchling/ask",
        "params": {"question": "Which file?", "options": []}}),
    );
    until("both rows", || w.ask.store.list(None).unwrap().len() == 2);
}

#[test]
fn a_notchling_ask_card_stays_on_this_mac() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let row = w.ask.store.list(None).unwrap().remove(0);
    let item = crate::ask_testkit::item_of(&w.ask, &row.id);
    assert_eq!(item.source.session.as_deref(), Some(w.id.as_str()));
    assert!(item.stays_on_node());
    assert!(w.ask.inbox.phone_items().iter().all(|i| i.id != item.id));
    assert!(w.ask.inbox.items().iter().any(|i| i.id == item.id));
    let refused = w.ask.inbox.decide_for_phone(
        &item.id,
        notchling_engine::inbox::ActionId::Choice1,
        "phone",
    );
    assert!(refused.is_err());
    assert_eq!(
        w.ask.store.get(&row.id).unwrap().unwrap().state,
        AskState::Open
    );
}

#[test]
fn a_session_id_with_colons_and_a_colon_rpc_id_still_answer_the_right_host() {
    let w = world();
    desk(&w).raise("ses:1", "0:q1", "Which file?", &[], "");
    desk(&w).raise("ses:1", "0:q1", "Which file?", &[], "");
    assert_eq!(w.ask.store.list(None).unwrap().len(), 1);
    desk(&w).withdraw("ses:1", "0:q1");
    assert_eq!(states(&w)[0].1, AskState::Gone);
}

#[test]
fn an_empty_rpc_id_dedupes_and_withdraws_like_any_other() {
    let w = world();
    desk(&w).raise("a", "", "Which file?", &[], "");
    desk(&w).raise("a", "", "Which file?", &[], "");
    assert_eq!(w.ask.store.list(None).unwrap().len(), 1);
    desk(&w).withdraw("a", "");
    assert_eq!(states(&w)[0].1, AskState::Gone);
}

#[test]
fn an_ask_key_is_a_number_then_the_rpc_id_and_names_no_session() {
    let w = world();
    desk(&w).raise("a", "1", "Which file?", &[], "");
    let key = w.ask.store.list(None).unwrap().remove(0).key;
    let (seq, rpc) = key
        .strip_prefix(super::KEY)
        .and_then(|rest| rest.split_once(':'))
        .expect("a sequence and an rpc id");
    assert!(seq.parse::<u64>().is_ok());
    assert_eq!(rpc, "1");
    assert_eq!(super::rpc_of(&key), Some("1"));
    assert!(!key.contains("notchling:a"));
}

#[test]
fn two_daemon_runs_started_in_the_same_moment_never_share_an_ask_key() {
    let first = super::AskKeys::starting(super::boot_seq());
    let second = super::AskKeys::starting(super::boot_seq());
    let taken: std::collections::HashSet<String> = (0..1000).map(|_| first.next("1")).collect();
    assert!((0..1000).all(|_| !taken.contains(&second.next("1"))));
}
