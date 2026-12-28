use super::*;
use notchling_engine::tools::agy::elsewhere::{Holder, DELEGATION_NOTE};
use std::sync::atomic::AtomicBool;

const DELEGATION: Holder = Holder {
    pid: 64817,
    delegation: true,
};

fn held_rig() -> (Rig, Arc<AtomicBool>, PathBuf) {
    let rig = rig(true);
    let held = Arc::new(AtomicBool::new(true));
    let flag = held.clone();
    rig.ops.elsewhere().set_finder(
        Arc::new(move |session: &str| {
            (session == SESSION && flag.load(Ordering::SeqCst)).then_some(DELEGATION)
        }),
        Duration::from_millis(20),
    );
    let log = rig.root.join(format!(
        "brain/{SESSION}/.system_generated/logs/transcript.jsonl"
    ));
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(
        &log,
        concat!(
            r#"{"type":"USER_INPUT","created_at":"2026-11-11T16:43:10Z","content":"<USER_REQUEST>\nReview it.\n</USER_REQUEST>"}"#,
            "\n"
        ),
    )
    .unwrap();
    (rig, held, log)
}

fn texts(reply: &Value) -> Vec<String> {
    reply["conversation"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            format!(
                "{}: {}",
                i["kind"]["type"].as_str().unwrap(),
                i["kind"]["data"]["text"].as_str().unwrap_or("")
            )
        })
        .collect()
}

#[test]
fn a_session_a_delegation_holds_is_read_from_its_log_and_never_sent_to() {
    let (rig, _held, _log) = held_rig();
    let opened = rig.call(OPEN, json!({"id": ROW})).unwrap();
    assert_eq!(opened["elsewhere"], DELEGATION_NOTE);
    assert_eq!(opened["loading"], false);
    assert!(rig.spawner.spawned().is_empty(), "no second agy on it");

    let read = rig.call(CONVERSATION, json!({"id": ROW})).unwrap();
    assert_eq!(read["open"], false);
    assert_eq!(read["working"], true, "the prompt has no answer yet");
    assert_eq!(read["elsewhere"], DELEGATION_NOTE);
    assert_eq!(
        texts(&read),
        [
            "user: Review it.".to_owned(),
            format!("notice: {DELEGATION_NOTE}")
        ]
    );
    let state = rig.call(STATE, json!({"id": ROW})).unwrap();
    assert_eq!(state["elsewhere"], DELEGATION_NOTE);
    assert_eq!(state["working"], true);

    let (code, message) = refused(rig.call(SEND, json!({"id": ROW, "text": "are you working?"})));
    assert_eq!(
        (code, message.as_str()),
        (ErrorCode::Failed, DELEGATION_NOTE)
    );
    assert!(rig.spawner.spawned().is_empty());
}

#[test]
fn the_log_growing_is_announced_and_the_answer_shows() {
    let (rig, _held, log) = held_rig();
    rig.call(OPEN, json!({"id": ROW})).unwrap();
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    use std::io::Write;
    writeln!(
        file,
        r#"{{"type":"PLANNER_RESPONSE","created_at":"2026-11-11T16:44:54Z","content":"VERDICT: FIX"}}"#
    )
    .unwrap();
    drop(file);
    rig.change("elsewhere");
    let read = rig.call(CONVERSATION, json!({"id": ROW})).unwrap();
    assert_eq!(read["working"], false);
    assert!(texts(&read).contains(&"assistant: VERDICT: FIX".to_owned()));
}

#[test]
fn once_the_delegation_lets_go_the_session_opens_as_usual() {
    let (rig, held, _log) = held_rig();
    rig.call(OPEN, json!({"id": ROW})).unwrap();
    held.store(false, Ordering::SeqCst);
    rig.change("released");
    let state = rig.call(STATE, json!({"id": ROW})).unwrap();
    assert_eq!(state["elsewhere"], Value::Null);
    rig.loaded();
    assert_eq!(rig.spawner.spawned().len(), 1);
}

#[test]
fn a_delegation_that_takes_the_session_after_chat_opened_it_blocks_the_send_then_reloads() {
    let (rig, held, _log) = held_rig();
    held.store(false, Ordering::SeqCst);
    let first = rig.loaded();
    held.store(true, Ordering::SeqCst);
    let (_, message) = refused(rig.call(SEND, json!({"id": ROW, "text": "hi"})));
    assert_eq!(message, DELEGATION_NOTE);
    assert!(
        first.requests("session/prompt").is_empty(),
        "nothing typed into it"
    );
    held.store(false, Ordering::SeqCst);
    rig.change("released");
    assert!(
        first.killed(),
        "the stale copy is closed, so the next open loads it all"
    );
}

type Asked = Arc<Mutex<Option<Value>>>;

fn shared_rig(gap: Duration) -> (Rig, Arc<AtomicBool>, Asked) {
    let asked = Asked::default();
    let prompt = asked.clone();
    let spawner = FakeSpawner::with_responder(Arc::new(move |m: &Value, p: &FakeHandle| {
        let reply = |result: Value| {
            p.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
        };
        match m["method"].as_str() {
            Some("initialize") => reply(json!({"protocolVersion": 1})),
            Some("session/load") => reply(json!({})),
            Some("session/prompt") => *prompt.lock().unwrap() = Some(m["id"].clone()),
            _ => {}
        }
    }));
    let rig = rig_with(true, spawner, Some("/fake/agy"));
    let held = Arc::new(AtomicBool::new(false));
    let flag = held.clone();
    rig.ops.elsewhere().set_finder(
        Arc::new(move |_: &str| flag.load(Ordering::SeqCst).then_some(DELEGATION)),
        gap,
    );
    (rig, held, asked)
}

fn working_here(rig: &Rig) {
    let state = rig.call(STATE, json!({"id": ROW})).unwrap();
    assert_eq!(state["working"], true);
    assert_eq!(state["elsewhere"], Value::Null);
    let ended = rig.room.named(topics::SESSION_CHANGED);
    let ended = ended.iter().find(|d| d["change"] == "turn_ended");
    assert_eq!(ended, None);
}

fn answer(rig: &Rig, asked: &Asked) {
    let id = asked.lock().unwrap().take().expect("a prompt");
    let process = rig.spawner.spawned().pop().unwrap();
    process.push(&json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn"}}));
    rig.change("turn_ended");
}

#[test]
fn a_turn_that_starts_as_a_terminal_lets_go_is_not_cut() {
    let gap = Duration::from_millis(200);
    let (rig, held, asked) = shared_rig(gap);
    held.store(true, Ordering::SeqCst);
    rig.call(OPEN, json!({"id": ROW})).unwrap();
    held.store(false, Ordering::SeqCst);
    rig.call(SEND, json!({"id": ROW, "text": "go on"})).unwrap();
    rig.change("turn_started");
    std::thread::sleep(gap * 3);
    working_here(&rig);
    answer(&rig, &asked);
}

#[test]
fn a_terminal_that_opens_and_leaves_during_our_turn_does_not_cut_it() {
    let gap = Duration::from_millis(20);
    let (rig, held, asked) = shared_rig(gap);
    rig.call(SEND, json!({"id": ROW, "text": "go on"})).unwrap();
    rig.change("turn_started");
    held.store(true, Ordering::SeqCst);
    assert!(rig.ops.check_session(SESSION).is_err());
    working_here(&rig);
    held.store(false, Ordering::SeqCst);
    std::thread::sleep(gap * 10);
    working_here(&rig);
    assert!(!rig.process().killed());
    answer(&rig, &asked);
    rig.change("released");
    assert!(rig.process().killed(), "the next turn loads it all");
}

#[test]
fn a_message_sent_as_a_terminal_lets_go_runs_on_a_fresh_copy() {
    let (rig, held, asked) = shared_rig(Duration::from_secs(30));
    let first = rig.loaded();
    held.store(true, Ordering::SeqCst);
    refused(rig.call(SEND, json!({"id": ROW, "text": "hi"})));
    held.store(false, Ordering::SeqCst);
    rig.call(SEND, json!({"id": ROW, "text": "hi"})).unwrap();
    rig.change("turn_started");
    assert!(first.requests("session/prompt").is_empty());
    assert!(first.killed());
    assert_eq!(rig.spawner.spawned().len(), 2);
    answer(&rig, &asked);
}
