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
    w.call(ops::SESSION_ANSWER, json!({"id": w.id, "answers": [[1]]}))
        .unwrap();
    until("the host's answer", || !reply(&w, "q1").is_empty());
    assert_eq!(reply(&w, "q1")[0]["result"], json!({"answer": "a.rs"}));
    let e = w
        .call(ops::SESSION_ANSWER, json!({"id": w.id, "answers": [[1]]}))
        .unwrap_err();
    assert_eq!(e.message, crate::agent_cards::ALREADY);
}

#[test]
fn a_repeated_ask_with_the_same_rpc_id_makes_one_row() {
    let w = world();
    ask(&w, "q1", json!(["a.rs", "b.rs"]));
    let desk: &dyn crate::agent_cards::AskDesk = &*w.ask.ops;
    desk.raise(
        w.id.trim_start_matches("notchling:"),
        "q1",
        "Which file?",
        &[],
        "",
    );
    assert_eq!(w.ask.store.list(None).unwrap().len(), 1);
}
