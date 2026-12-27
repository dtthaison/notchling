use super::*;

fn transcript_of(dir: &Path, id: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = transcript_of(&path, id) {
                return Some(found);
            }
        } else if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(id))
        {
            return Some(path);
        }
    }
    None
}

fn option_of(options: &Value, id: &str) -> Value {
    options
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()
        .clone()
}

fn values_of(option: &Value) -> Vec<String> {
    option["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["value"].as_str().unwrap().to_string())
        .collect()
}

pub(super) fn pending_prompt(
    rig: &Rig,
    id: &str,
    text: &str,
    outbox: Option<&str>,
) -> Receiver<Result<Value, String>> {
    let (tx, rx) = channel();
    let mut params = json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]});
    if let Some(outbox) = outbox {
        params["_meta"] = json!({"outbox": outbox});
    }
    rig.client.request(
        "session/prompt",
        params,
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rx
}

#[test]
fn prompts_back_to_back_are_never_refused_as_busy() {
    let rig = rig();
    let id = rig.begin(json!({}));
    for n in 0..60 {
        rig.fake.push(Ok(text_answer("ok")));
        let done = rig.prompt(&id, &format!("turn {n}"), None).unwrap();
        assert_eq!(done["stopReason"], "end_turn");
    }
}

#[test]
fn eof_while_a_session_is_being_made_stops_the_waits_and_writes_nothing() {
    let rig = rig();
    rig.gate.hold_models.store(true, Ordering::SeqCst);
    rig.ask("initialize", json!({})).unwrap();
    rig.client.request(
        "session/new",
        json!({"cwd": rig.folder.display().to_string(), "mcpServers": [], "_meta": {"model": "q"}}),
        Box::new(|_| {}),
    );
    rig.wait_inside();
    let started = Instant::now();
    let (code, home, _folder, _) = rig.close();
    assert_eq!(code, 0);
    assert!(started.elapsed() < WAIT);
    let mut lines = Vec::new();
    collect(&home.join("sessions"), "", &mut lines);
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn a_process_signal_ends_a_running_session_and_releases_the_lease() {
    let mut rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let _ = pending_prompt(&rig, &id, "long", None);
    rig.wait_inside();
    rig.signal.store(true, Ordering::SeqCst);
    assert_eq!(rig.server.wait(), 0);
    assert!(lease_freed(&rig.home, &id));
    let ends: Vec<Value> = rig
        .lines(&id)
        .into_iter()
        .filter(|l| l["t"] == "turn_end")
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["reason"], "interrupted");
}

#[test]
fn a_panic_in_a_turn_still_drops_the_queue_closes_the_connection_and_frees_the_lease() {
    let mut rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let _ = pending_prompt(&rig, &id, "boom", None);
    rig.wait_inside();
    rig.ask(
        "_notchling/queue",
        json!({"sessionId": id, "text": "later"}),
    )
    .unwrap();
    rig.gate.panic_chat.store(true, Ordering::SeqCst);
    rig.release();
    assert_eq!(rig.server.wait(), 1);
    let until = Instant::now() + WAIT;
    while !rig.heard.ended.load(Ordering::SeqCst) {
        assert!(Instant::now() < until, "the connection was never closed");
        std::thread::sleep(Duration::from_millis(10));
    }
    let lines = rig.lines(&id);
    let dropped = lines.iter().find(|l| l["t"] == "dropped").unwrap();
    assert_eq!(dropped["reason"], "session_closed");
    assert!(lease_freed(&rig.home, &id));
}

#[test]
fn a_load_refused_by_another_holder_reads_and_writes_nothing() {
    let rig = rig();
    rig.fake.push(Ok(text_answer("hi")));
    let id = rig.begin(json!({}));
    rig.prompt(&id, "hello", None).unwrap();
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let path = transcript_of(&home.join("sessions"), &id).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.pop(), Some(b'\n'));
    std::fs::write(&path, &bytes).unwrap();
    let held = await_lease(&home, &id).unwrap();
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    let error = rig
        .ask(
            "session/load",
            json!({"sessionId": id, "cwd": rig.folder.display().to_string()}),
        )
        .unwrap_err();
    assert!(error.contains("open somewhere else"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    drop(held);
}

#[test]
fn an_empty_outbox_id_is_not_remembered() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let _ = pending_prompt(&rig, &id, "busy", None);
    rig.wait_inside();
    let first = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "a", "outbox": ""}),
        )
        .unwrap();
    let second = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "b", "outbox": ""}),
        )
        .unwrap();
    assert_eq!(first["duplicate"], false);
    assert_eq!(second["duplicate"], false);
    assert_ne!(first["id"], second["id"]);
}

#[test]
fn a_prompt_in_flight_already_holds_its_outbox_id() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let _ = pending_prompt(&rig, &id, "busy", Some("ob-9"));
    rig.wait_inside();
    let again = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "busy", "outbox": "ob-9"}),
        )
        .unwrap();
    assert_eq!(again["duplicate"], true);
    let back = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "outbox": "ob-9"}),
        )
        .unwrap();
    assert_eq!(back["taken"], false);
    let resent = rig.prompt(&id, "busy", Some("ob-9")).unwrap();
    assert_eq!(resent["_meta"]["duplicate"], true);
}

#[test]
fn a_loaded_session_takes_the_config_changes_made_since_it_began() {
    let rig = rig();
    let id = rig.begin(json!({"mode": "ask"}));
    for (option, value) in [("model", "other"), ("effort", "high"), ("mode", "edits")] {
        rig.ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": option, "value": value}),
        )
        .unwrap();
    }
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    let loaded = rig
        .ask(
            "session/load",
            json!({"sessionId": id, "cwd": rig.folder.display().to_string(), "_meta": {"context": 8192}}),
        )
        .unwrap();
    let options = &loaded["configOptions"];
    assert_eq!(option_of(options, "model")["currentValue"], "other");
    assert_eq!(option_of(options, "mode")["currentValue"], "edits");
    assert_eq!(option_of(options, "effort")["currentValue"], "high");
}

#[test]
fn the_default_effort_is_only_listed_while_it_is_current_and_can_be_chosen_then() {
    let rig = rig();
    let id = rig.begin(json!({}));
    let set = |value: &str| {
        rig.ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "effort", "value": value}),
        )
    };
    let kept = set("default").unwrap();
    let effort = option_of(&kept["configOptions"], "effort");
    assert_eq!(effort["currentValue"], "default");
    assert!(values_of(&effort).contains(&"default".to_string()));
    let high = set("high").unwrap();
    let effort = option_of(&high["configOptions"], "effort");
    assert_eq!(effort["currentValue"], "high");
    assert!(!values_of(&effort).contains(&"default".to_string()));
    assert!(set("default").is_err());
}

#[test]
fn nothing_is_acknowledged_once_the_process_is_told_to_stop() {
    let mut rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let _ = pending_prompt(&rig, &id, "long", None);
    rig.wait_inside();
    rig.signal.store(true, Ordering::SeqCst);
    for method in ["_notchling/queue", "_notchling/steer"] {
        let sent = rig.ask(method, json!({"sessionId": id, "text": "late"}));
        assert!(sent.is_err(), "{method} was acknowledged: {sent:?}");
    }
    assert!(rig
        .ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "effort", "value": "high"}),
        )
        .is_err());
    assert_eq!(rig.server.wait(), 0);
    let lines = rig.lines(&id);
    assert!(lines.iter().all(|l| l["t"] != "queued"), "{lines:?}");
}

#[test]
fn a_signal_during_setup_ends_the_server_without_answering_the_request() {
    let mut rig = rig();
    rig.gate.hold_models.store(true, Ordering::SeqCst);
    rig.ask("initialize", json!({})).unwrap();
    let (tx, rx) = channel();
    rig.client.request(
        "session/new",
        json!({"cwd": rig.folder.display().to_string(), "mcpServers": [], "_meta": {"model": "q"}}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    rig.signal.store(true, Ordering::SeqCst);
    assert_eq!(rig.server.wait(), 0);
    let answer = rx.recv_timeout(WAIT).unwrap();
    let message = answer.unwrap_err();
    assert!(!message.contains("went away"), "{message}");
}

#[test]
fn a_panic_outside_the_session_still_closes_the_connection() {
    let mut rig = rig();
    rig.gate.panic_models.store(true, Ordering::SeqCst);
    rig.ask("initialize", json!({})).unwrap();
    rig.client.request(
        "session/new",
        json!({"cwd": rig.folder.display().to_string(), "mcpServers": [], "_meta": {"model": "q"}}),
        Box::new(|_| {}),
    );
    assert_eq!(rig.server.wait(), 101);
    let until = Instant::now() + WAIT;
    while !rig.heard.ended.load(Ordering::SeqCst) {
        assert!(Instant::now() < until, "the connection was never closed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn wait_notes(rig: &Rig, method: &str, count: usize) -> Vec<Value> {
    let until = Instant::now() + WAIT;
    loop {
        let heard = rig.notes(method);
        if heard.len() >= count {
            return heard;
        }
        assert!(Instant::now() < until, "never heard {method}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_prompt_with_an_outbox_is_accepted_and_each_queued_turn_announces_its_start() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "first"}], "_meta": {"outbox": "ob-1"}}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    let accepted = wait_notes(&rig, "_notchling/accepted", 1);
    assert_eq!(accepted[0]["outbox"], "ob-1");
    assert_eq!(accepted[0]["sessionId"], id);
    assert!(rig.notes("_notchling/turn_start").is_empty());
    rig.ask(
        "_notchling/queue",
        json!({"sessionId": id, "text": "second", "outbox": "ob-2"}),
    )
    .unwrap();
    rig.fake.push(Ok(text_answer("one")));
    rig.fake.push(Ok(text_answer("two")));
    rig.release();
    rx.recv_timeout(WAIT).unwrap().unwrap();
    let ends = wait_notes(&rig, "_notchling/turn_end", 1);
    assert_eq!(ends[0]["sessionId"], id);
    let starts = rig.notes("_notchling/turn_start");
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0]["sessionId"], id);
}

fn starts(heard: &Heard) -> usize {
    let notes = heard.notes.lock().unwrap();
    notes
        .iter()
        .filter(|(m, _)| m == "_notchling/turn_start")
        .count()
}

pub(super) fn turns(rig: &Rig) -> Vec<String> {
    let notes = rig.heard.notes.lock().unwrap();
    notes
        .iter()
        .filter(|(m, _)| m == "_notchling/turn_start" || m == "_notchling/turn_end")
        .map(|(m, _)| m.trim_start_matches("_notchling/").to_string())
        .collect()
}

fn queue(rig: &Rig, id: &str, text: &str, outbox: &str) -> Value {
    rig.ask(
        "_notchling/queue",
        json!({"sessionId": id, "text": text, "outbox": outbox}),
    )
    .unwrap()
}

#[test]
fn a_queued_turn_is_announced_before_the_prompt_is_answered() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    let heard = rig.heard.clone();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "first"}]}),
        Box::new(move |r| {
            let _ = tx.send((r, starts(&heard)));
        }),
    );
    rig.wait_inside();
    queue(&rig, &id, "second", "ob-2");
    queue(&rig, &id, "third", "ob-3");
    rig.fake.push(Ok(text_answer("one")));
    rig.fake.push(Ok(text_answer("two")));
    rig.fake.push(Ok(text_answer("three")));
    rig.release();
    let (answer, announced) = rx.recv_timeout(WAIT).unwrap();
    assert_eq!(answer.unwrap()["stopReason"], "end_turn");
    assert_eq!(announced, 1, "turn_start comes before the answer");
    wait_notes(&rig, "_notchling/turn_end", 2);
    assert_eq!(
        turns(&rig),
        ["turn_start", "turn_start", "turn_end", "turn_end"],
        "the next turn starts before the last one is reported over"
    );
}

#[test]
fn a_message_queued_to_an_idle_session_is_announced_before_its_ack() {
    let rig = rig();
    let id = rig.begin(json!({}));
    rig.fake.push(Ok(text_answer("two")));
    let (tx, rx) = channel();
    let heard = rig.heard.clone();
    rig.client.request(
        "_notchling/queue",
        json!({"sessionId": id, "text": "second", "outbox": "ob-2"}),
        Box::new(move |r| {
            let _ = tx.send((r, starts(&heard)));
        }),
    );
    let (ack, announced) = rx.recv_timeout(WAIT).unwrap();
    assert_eq!(ack.unwrap()["duplicate"], false);
    assert_eq!(announced, 1, "turn_start comes before the ack");
    wait_notes(&rig, "_notchling/turn_end", 1);
    assert_eq!(turns(&rig), ["turn_start", "turn_end"]);
    let user = rig.lines(&id).into_iter().find(|l| l["t"] == "user");
    assert_eq!(user.unwrap()["outbox"], "ob-2");
}

#[test]
fn a_load_drops_the_messages_the_last_host_left_queued() {
    let rig = rig();
    rig.fake.push(Ok(text_answer("first answer")));
    let id = rig.begin(json!({}));
    rig.prompt(&id, "remember me", Some("ob-1")).unwrap();
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let path = transcript_of(&home.join("sessions"), &id).unwrap();
    let lost = r#"{"v":1,"t":"queued","ts":1,"id":"q9","text":"lost","delivery":"queue","source":"chat","outbox":"ob-9"}"#;
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str(lost);
    text.push('\n');
    std::fs::write(&path, text).unwrap();
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    rig.ask(
        "session/load",
        json!({"sessionId": id, "cwd": rig.folder.display().to_string(), "mcpServers": []}),
    )
    .unwrap();
    let dropped: Vec<Value> = rig
        .lines(&id)
        .into_iter()
        .filter(|l| l["t"] == "dropped")
        .collect();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
    assert_eq!(dropped[0]["id"], "q9");
    assert_eq!(dropped[0]["reason"], "host_gone");
    let taken = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "outbox": "ob-9"}),
        )
        .unwrap();
    assert_eq!(taken["taken"], false);
    let kept = rig.prompt(&id, "remember me", Some("ob-1")).unwrap();
    assert_eq!(kept["_meta"]["duplicate"], true);
    rig.fake.push(Ok(text_answer("again")));
    let again = queue(&rig, &id, "lost", "ob-9");
    assert_eq!(
        again["duplicate"], false,
        "a dropped message can be sent again"
    );
    wait_notes(&rig, "_notchling/turn_end", 1);
}
