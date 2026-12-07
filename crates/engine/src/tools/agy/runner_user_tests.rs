use super::*;
use crate::tools::acp::fake::Responder;

fn update(process: &FakeHandle, kind: &str, text: &str) {
    process.push(&json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"update": {"sessionUpdate": kind,
                              "content": {"type": "text", "text": text}}}}));
}

fn answering(echo: &'static [&'static str]) -> FakeSpawner {
    let responder: Responder = Arc::new(move |m, p| match m["method"].as_str() {
        Some("initialize") => ok(p, m, json!({"protocolVersion": 1})),
        Some("session/load") => ok(p, m, json!({})),
        Some("session/prompt") => {
            for chunk in echo {
                update(p, "user_message_chunk", chunk);
            }
            update(p, "agent_message_chunk", "done");
            ok(p, m, json!({"stopReason": "end_turn"}));
        }
        _ => {}
    });
    FakeSpawner::with_responder(responder)
}

fn users(rig: &Rig) -> Vec<String> {
    rig.runner
        .peek_conversation(SESSION)
        .map(|c| c.items)
        .unwrap_or_default()
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::User { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn wait_for_turns(rig: &Rig, n: usize) {
    let end = Instant::now() + Duration::from_secs(10);
    while rig.events.count(|c| matches!(c, Change::TurnEnded(_))) < n {
        assert!(Instant::now() < end, "turn {n} never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_prompt_puts_the_users_own_turn_in_the_conversation_before_the_reply() {
    let rig = rig_with(answering(&[]), Some("/fake/agy"));
    loaded(&rig);
    rig.runner.prompt(SESSION, "hi there", "/work").unwrap();
    wait_for_turns(&rig, 1);
    let items = rig.runner.peek_conversation(SESSION).unwrap().items;
    let user = items
        .iter()
        .position(|i| matches!(&i.kind, ItemKind::User { text, .. } if text == "hi there"))
        .expect("a user row with the text");
    let reply = items
        .iter()
        .position(|i| matches!(&i.kind, ItemKind::Assistant { text } if text == "done"))
        .unwrap();
    assert!(user < reply);
    assert!(items[user].date.is_some());
}

#[test]
fn an_echoed_user_message_does_not_add_a_second_row() {
    let rig = rig_with(answering(&["hi ", "there"]), Some("/fake/agy"));
    loaded(&rig);
    rig.runner.prompt(SESSION, "hi there", "/work").unwrap();
    wait_for_turns(&rig, 1);
    assert_eq!(users(&rig), ["hi there"]);
}

#[test]
fn an_echo_that_differs_still_shows_as_the_servers_own_row() {
    let rig = rig_with(answering(&["something else"]), Some("/fake/agy"));
    loaded(&rig);
    rig.runner.prompt(SESSION, "hi there", "/work").unwrap();
    wait_for_turns(&rig, 1);
    assert_eq!(users(&rig), ["hi there", "something else"]);
}

#[test]
fn a_message_sent_while_a_turn_runs_is_refused_and_goes_out_once_the_turn_ends() {
    let hold = Arc::new(Mutex::new(None));
    let seen = hold.clone();
    let responder: Responder = Arc::new(move |m, p| match m["method"].as_str() {
        Some("initialize") => ok(p, m, json!({"protocolVersion": 1})),
        Some("session/load") => ok(p, m, json!({})),
        Some("session/prompt") => {
            let mut held = seen.lock().unwrap();
            match held.is_none() {
                true => *held = Some(m.clone()),
                false => ok(p, m, json!({"stopReason": "end_turn"})),
            }
        }
        _ => {}
    });
    let rig = rig_with(FakeSpawner::with_responder(responder), Some("/fake/agy"));
    let process = loaded(&rig);
    rig.runner.prompt(SESSION, "first", "/work").unwrap();
    assert_eq!(
        rig.runner.prompt(SESSION, "second", "/work"),
        Err(RunError::Busy)
    );
    assert_eq!(users(&rig), ["first"]);
    let request = hold.lock().unwrap().clone().unwrap();
    ok(&process, &request, json!({"stopReason": "end_turn"}));
    wait_for_turns(&rig, 1);
    assert!(!rig.runner.is_working(SESSION));
    rig.runner.prompt(SESSION, "second", "/work").unwrap();
    wait_for_turns(&rig, 2);
    assert_eq!(users(&rig), ["first", "second"]);
}

#[test]
fn a_failed_load_adds_no_user_row() {
    let responder: Responder = Arc::new(|m, p| match m["method"].as_str() {
        Some("initialize") => ok(p, m, json!({"protocolVersion": 1})),
        Some("session/load") => p.push(&json!({"jsonrpc": "2.0", "id": m["id"],
            "error": {"code": -1, "message": "no such conversation"}})),
        _ => {}
    });
    let rig = rig_with(FakeSpawner::with_responder(responder), Some("/fake/agy"));
    let _ = rig
        .runner
        .dispatch(SESSION, "hi", "/work", Duration::from_secs(10));
    assert!(users(&rig).is_empty());
}
