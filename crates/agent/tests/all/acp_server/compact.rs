use super::more::pending_prompt;
use super::*;

const WINDOW: u64 = 100_000;
const HEAD: &str = "Summary of the earlier conversation:\nShort summary.";

fn detail() -> String {
    "OLDDETAIL ".repeat(10_000)
}

fn heavy(text: &str) -> ScriptedAnswer {
    let chunks = [
        text_chunk(text),
        finish_chunk("stop"),
        usage_chunk(30_000, 3),
    ];
    ScriptedAnswer::new(200, &sse(&chunks))
}

fn say(rig: &Rig, id: &str, ask: &str, said: &str) {
    rig.fake.push(Ok(heavy(said)));
    rig.prompt(id, ask, None).unwrap();
}

fn talked(rig: &Rig) -> String {
    let id = rig.begin(json!({"context": WINDOW}));
    say(rig, &id, "first question", &detail());
    say(rig, &id, "second question", "Second answer.");
    say(rig, &id, "third question", "Third answer.");
    id
}

fn compact(rig: &Rig, id: &str) -> Result<Value, String> {
    rig.ask("session/compact", json!({"sessionId": id}))
}

fn pending_compact(rig: &Rig, id: &str) -> Receiver<Result<Value, String>> {
    let (tx, rx) = channel();
    rig.client.request(
        "session/compact",
        json!({"sessionId": id}),
        Box::new(move |result| {
            let _ = tx.send(result);
        }),
    );
    rx
}

fn answered(pending: &Receiver<Result<Value, String>>) -> Result<Value, String> {
    pending
        .recv_timeout(WAIT)
        .expect("session/compact never answered")
}

fn compactions(rig: &Rig, id: &str) -> Vec<Value> {
    rig.lines(id)
        .into_iter()
        .filter(|l| l["t"] == "compaction")
        .collect()
}

fn messages(body: &Value) -> &[Value] {
    body["messages"].as_array().unwrap()
}

#[test]
fn initialize_offers_compaction() {
    let rig = rig();
    let init = rig
        .ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    assert_eq!(
        init["agentCapabilities"]["_meta"]["notchling"]["compact"],
        true
    );
}

#[test]
fn a_compaction_summarizes_and_tells_the_new_context() {
    let rig = rig();
    let id = talked(&rig);
    let seen = rig.updates("usage_update").len();
    rig.fake.push(Ok(text_answer("Short summary.")));
    let done = rig
        .ask(
            "session/compact",
            json!({"sessionId": id, "focus": " keep the parser "}),
        )
        .unwrap();
    assert_eq!(done, json!({"compacted": true}));
    let summary = rig.chat_bodies()[3].clone();
    assert!(summary.get("tools").is_none());
    let asked = text_of_message(&messages(&summary)[0]);
    assert!(asked.ends_with("User's focus: keep the parser"), "{asked}");
    assert!(text_of_message(&messages(&summary)[1]).contains("OLDDETAIL"));
    let lines = compactions(&rig, &id);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["upTo"], "a1-1");
    let usage = rig.updates("usage_update");
    assert_eq!(usage.len(), seen + 1);
    let now = &usage[seen];
    assert_eq!(now["used"], lines[0]["after"]);
    assert!(now["used"].as_u64().unwrap() < 30_000, "{now}");
    assert_eq!(now["size"], WINDOW);
    say(&rig, &id, "fourth question", "Fourth answer.");
    let next = rig.chat_bodies()[4].clone();
    assert!(!next.to_string().contains("OLDDETAIL"));
    assert!(text_of_message(&messages(&next)[1]).starts_with(HEAD));
}

#[test]
fn a_compacted_session_loads_compacted() {
    let rig = rig();
    let id = talked(&rig);
    rig.fake.push(Ok(text_answer("Short summary.")));
    compact(&rig, &id).unwrap();
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    rig.ask(
        "session/load",
        json!({"sessionId": id, "cwd": rig.folder.display().to_string(), "_meta": {"context": WINDOW}}),
    )
    .unwrap();
    say(&rig, &id, "fourth question", "Fourth answer.");
    let next = rig.chat_bodies()[0].clone();
    assert!(!next.to_string().contains("OLDDETAIL"));
    assert!(text_of_message(&messages(&next)[1]).starts_with(HEAD));
    assert_eq!(text_of_message(&messages(&next)[2]), "second question");
}

#[test]
fn a_failing_model_leaves_the_conversation_as_it_was() {
    let rig = rig();
    let notes = rig.folder.join("notes.txt");
    std::fs::write(&notes, "KEEPME ".repeat(200)).unwrap();
    let id = rig.begin(json!({"context": WINDOW}));
    rig.fake.push(Ok(tool_answer(
        "c1",
        "Read",
        &json!({"file_path": notes.display().to_string()}).to_string(),
    )));
    say(&rig, &id, "read it", "Read.");
    say(&rig, &id, "second question", "Second answer.");
    say(&rig, &id, "third question", "Third answer.");
    let seen = rig.updates("usage_update").len();
    rig.fake.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"no summary today"}}"#,
    )));
    let failed = compact(&rig, &id).unwrap_err();
    assert!(
        failed.contains("Couldn't compact the conversation"),
        "{failed}"
    );
    assert!(failed.contains("no summary today"), "{failed}");
    rig.fake.push(Ok(text_answer("")));
    let empty = compact(&rig, &id).unwrap_err();
    assert!(empty.contains("empty or cut off"), "{empty}");
    assert!(compactions(&rig, &id).is_empty());
    assert_eq!(rig.updates("usage_update").len(), seen);
    say(&rig, &id, "fourth question", "Fourth answer.");
    let bodies = rig.chat_bodies();
    let before = messages(&bodies[bodies.len() - 4]);
    let after = messages(&bodies[bodies.len() - 1]);
    assert!(before
        .iter()
        .any(|m| m["role"] == "tool" && text_of_message(m).contains("KEEPME")));
    assert_eq!(&after[..before.len()], before);
}

#[test]
fn a_compaction_with_nothing_earlier_says_so() {
    let rig = rig();
    let id = rig.begin(json!({}));
    assert_eq!(
        compact(&rig, &id).unwrap(),
        json!({"compacted": false, "reason": "There's no earlier conversation to compact."})
    );
    assert!(rig.chat_bodies().is_empty());
    assert!(compactions(&rig, &id).is_empty());
}

#[test]
fn a_compaction_needs_this_session() {
    let rig = rig();
    rig.ask("initialize", json!({})).unwrap();
    let early = compact(&rig, "x").unwrap_err();
    assert!(early.contains("session/new"), "{early}");
    rig.begin(json!({}));
    let wrong = compact(&rig, "x").unwrap_err();
    assert!(wrong.contains("not this session"), "{wrong}");
}

#[test]
fn a_compaction_is_refused_while_a_turn_runs() {
    let rig = rig();
    let id = talked(&rig);
    rig.hold();
    let pending = pending_prompt(&rig, &id, "long", None);
    rig.wait_inside();
    let refused = compact(&rig, &id).unwrap_err();
    assert!(refused.contains("A turn is running"), "{refused}");
    rig.fake.push(Ok(heavy("Done.")));
    rig.release();
    assert_eq!(answered(&pending).unwrap()["stopReason"], "end_turn");
    assert!(compactions(&rig, &id).is_empty());
    assert_eq!(rig.chat_bodies().len(), 4);
}

#[test]
fn of_two_compactions_at_once_one_runs() {
    let rig = rig();
    let id = talked(&rig);
    rig.hold();
    let first = pending_compact(&rig, &id);
    rig.wait_inside();
    let second = compact(&rig, &id).unwrap_err();
    assert!(second.contains("already being compacted"), "{second}");
    let prompted = rig.prompt(&id, "meanwhile", None).unwrap_err();
    assert!(prompted.contains("_notchling/queue"), "{prompted}");
    rig.fake.push(Ok(text_answer("Short summary.")));
    rig.release();
    assert_eq!(answered(&first).unwrap(), json!({"compacted": true}));
    assert_eq!(compactions(&rig, &id).len(), 1);
    assert_eq!(rig.chat_bodies().len(), 4);
    rig.hold();
    let pending = pending_prompt(&rig, &id, "long", None);
    rig.wait_inside();
    let refused = compact(&rig, &id).unwrap_err();
    assert!(refused.contains("A turn is running"), "{refused}");
    rig.fake.push(Ok(heavy("Done.")));
    rig.release();
    answered(&pending).unwrap();
}

#[test]
fn a_message_queued_while_compacting_runs_after_it() {
    let rig = rig();
    let id = talked(&rig);
    rig.hold();
    let pending = pending_compact(&rig, &id);
    rig.wait_inside();
    rig.ask(
        "_notchling/queue",
        json!({"sessionId": id, "text": "fourth question"}),
    )
    .unwrap();
    rig.fake.push(Ok(text_answer("Short summary.")));
    rig.fake.push(Ok(heavy("Fourth answer.")));
    rig.release();
    assert_eq!(answered(&pending).unwrap(), json!({"compacted": true}));
    let until = Instant::now() + WAIT;
    while rig.notes("_notchling/turn_end").is_empty() {
        assert!(Instant::now() < until, "the queued turn never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
    let bodies = rig.chat_bodies();
    assert_eq!(bodies.len(), 5);
    assert!(text_of_message(&messages(&bodies[4])[1]).starts_with(HEAD));
    let last = messages(&bodies[4]).last().unwrap();
    assert_eq!(text_of_message(last), "fourth question");
}

#[test]
fn a_cancel_stops_a_compaction_and_keeps_the_conversation() {
    let rig = rig();
    let id = talked(&rig);
    rig.hold();
    let pending = pending_compact(&rig, &id);
    rig.wait_inside();
    rig.client
        .notify("session/cancel", json!({"sessionId": id}));
    let stopped = answered(&pending).unwrap_err();
    assert!(stopped.contains("Couldn't compact"), "{stopped}");
    rig.release();
    assert!(compactions(&rig, &id).is_empty());
    say(&rig, &id, "fourth question", "Fourth answer.");
    let next = rig.chat_bodies().pop().unwrap();
    assert!(next.to_string().contains("OLDDETAIL"));
}

#[test]
fn a_message_waiting_on_a_stopped_compaction_runs_once() {
    let rig = rig();
    let id = talked(&rig);
    rig.hold();
    let pending = pending_compact(&rig, &id);
    rig.wait_inside();
    rig.ask(
        "_notchling/queue",
        json!({"sessionId": id, "text": "fourth question"}),
    )
    .unwrap();
    rig.fake.push(Ok(heavy("Fourth answer.")));
    rig.client
        .notify("session/cancel", json!({"sessionId": id}));
    let stopped = answered(&pending).unwrap_err();
    assert!(stopped.contains("Couldn't compact"), "{stopped}");
    rig.wait_inside();
    rig.release();
    let until = Instant::now() + WAIT;
    while rig.notes("_notchling/turn_end").is_empty() {
        assert!(Instant::now() < until, "the waiting message never ran");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(compactions(&rig, &id).is_empty());
    say(&rig, &id, "fifth question", "Fifth answer.");
    let next = rig.chat_bodies().pop().unwrap();
    let asked = messages(&next)
        .iter()
        .filter(|m| text_of_message(m) == "fourth question")
        .count();
    assert_eq!(asked, 1);
    assert_eq!(rig.notes("_notchling/turn_start").len(), 1);
}

#[test]
fn a_model_chosen_before_compacting_writes_the_summary() {
    let rig = rig();
    let id = talked(&rig);
    rig.ask(
        "session/set_config_option",
        json!({"sessionId": id, "configId": "model", "value": "other"}),
    )
    .unwrap();
    rig.fake.push(Ok(text_answer("Short summary.")));
    compact(&rig, &id).unwrap();
    assert_eq!(rig.chat_bodies()[3]["model"], "other");
}

fn too_long(tokens: u64) -> ScriptedAnswer {
    let message = format!(
        "This model's maximum context length is {tokens} tokens. However, your messages resulted in 99999 tokens."
    );
    ScriptedAnswer::new(400, &json!({"error": {"message": message}}).to_string())
}

#[test]
fn a_compaction_reports_the_same_context_size_as_the_turns() {
    let rig = rig();
    let id = talked(&rig);
    let long = "MORE ".repeat(12_000);
    rig.fake.push(Ok(too_long(65_536)));
    rig.fake.push(Ok(text_answer("Earlier summary.")));
    rig.fake.push(Ok(text_answer("Fourth answer.")));
    rig.prompt(&id, "fourth question", None).unwrap();
    assert_eq!(compactions(&rig, &id).len(), 1, "the window was lowered");
    for ask in ["fifth question", "sixth question"] {
        rig.fake.push(Ok(text_answer(&long)));
        rig.prompt(&id, ask, None).unwrap();
    }
    rig.fake.push(Ok(text_answer("Short summary.")));
    assert_eq!(compact(&rig, &id).unwrap(), json!({"compacted": true}));
    let sizes: Vec<u64> = rig
        .updates("usage_update")
        .iter()
        .map(|update| update["size"].as_u64().unwrap())
        .collect();
    assert!(sizes.iter().all(|size| *size == WINDOW), "{sizes:?}");
}

#[test]
fn a_session_loaded_again_holds_what_the_one_in_memory_held() {
    let rig = rig();
    let notes = rig.folder.join("notes.txt");
    std::fs::write(&notes, "KEEPME ".repeat(200)).unwrap();
    let id = rig.begin(json!({"context": WINDOW}));
    say(&rig, &id, "first question", &detail());
    rig.fake.push(Ok(tool_answer(
        "c1",
        "Read",
        &json!({"file_path": notes.display().to_string()}).to_string(),
    )));
    say(&rig, &id, "read it", "Read.");
    say(&rig, &id, "third question", "Third answer.");
    say(&rig, &id, "fourth question", "Fourth answer.");
    rig.fake.push(Ok(text_answer("Short summary.")));
    assert_eq!(compact(&rig, &id).unwrap(), json!({"compacted": true}));
    rig.fake.push(Ok(text_answer("Fifth answer.")));
    rig.prompt(&id, "fifth question", None).unwrap();
    let held = rig.chat_bodies().pop().unwrap();
    assert!(held.to_string().contains("output dropped"), "{held}");
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    rig.ask(
        "session/load",
        json!({"sessionId": id, "cwd": rig.folder.display().to_string(), "_meta": {"context": WINDOW}}),
    )
    .unwrap();
    say(&rig, &id, "sixth question", "Sixth answer.");
    let loaded = rig.chat_bodies().pop().unwrap();
    let held = messages(&held);
    assert!(text_of_message(&messages(&loaded)[1]).starts_with(HEAD));
    assert_eq!(&messages(&loaded)[2..held.len()], &held[2..]);
}
