use super::*;

const HEAD: &str = "Summary of the earlier conversation:\nShort summary.";

struct Held {
    inner: Arc<ScriptedStream>,
    held: Arc<AtomicBool>,
    entered: Mutex<Sender<()>>,
}

impl HttpStream for Held {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        if request.url.ends_with("/chat/completions") && self.held.load(Ordering::SeqCst) {
            let _ = self.entered.lock().unwrap().send(());
            let until = Instant::now() + WAIT;
            while self.held.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    return Err("cancelled".into());
                }
                if Instant::now() > until {
                    return Err("the test never let the request go".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        self.inner.open(request, cancel)
    }
}

fn held_term() -> (Term, Arc<AtomicBool>, Receiver<()>) {
    let held = Arc::new(AtomicBool::new(false));
    let (tx, entered) = channel();
    let term = Term::start_over({
        let held = held.clone();
        move |inner| {
            Arc::new(Held {
                inner,
                held,
                entered: Mutex::new(tx),
            })
        }
    });
    (term, held, entered)
}

fn talked(term: &Term, chat: &Chat) {
    for (ask, said) in [
        ("first question", "First answer."),
        ("second question", "Second answer."),
    ] {
        term.fake.push(Ok(text_answer(said)));
        term.type_in(&format!("{ask}\n"));
        assert!(term.screen_has(said), "{}", term.screen.text());
    }
    ended(chat, 2);
}

fn ended(chat: &Chat, turns: usize) {
    let until = Instant::now() + WAIT;
    while chat.count("_notchling/turn_end") < turns {
        assert!(Instant::now() < until, "chat never saw {turns} turns end");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn contexts(chat: &Chat) -> Vec<(u64, u64)> {
    chat.client
        .notes
        .lock()
        .unwrap()
        .iter()
        .filter(|(method, _)| method == "session/update")
        .map(|(_, params)| &params["update"])
        .filter(|update| update["sessionUpdate"] == "usage_update")
        .map(|update| {
            (
                update["used"].as_u64().unwrap(),
                update["size"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn compactions(dir: &Path, found: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            compactions(&path, found);
        } else if path.extension().is_some_and(|x| x == "jsonl") {
            let lines = std::fs::read_to_string(&path).unwrap();
            found.extend(
                lines
                    .lines()
                    .map(|line| serde_json::from_str::<Value>(line).unwrap())
                    .filter(|line| line["t"] == "compaction"),
            );
        }
    }
}

struct Late {
    inner: Arc<ScriptedStream>,
    armed: Arc<AtomicBool>,
}

struct StopsOnDrop {
    body: Box<dyn Read + Send>,
    cancel: Arc<AtomicBool>,
}

impl Read for StopsOnDrop {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.body.read(buf)
    }
}

impl Drop for StopsOnDrop {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl HttpStream for Late {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        let mut response = self.inner.open(request, cancel.clone())?;
        if request.url.ends_with("/chat/completions") && self.armed.load(Ordering::SeqCst) {
            response.body = Box::new(StopsOnDrop {
                body: response.body,
                cancel,
            });
        }
        Ok(response)
    }
}

fn last(chat: &Chat, method: &str) -> Value {
    let notes = chat.client.notes.lock().unwrap();
    let found = notes.iter().rev().find(|(m, _)| m == method);
    found
        .unwrap_or_else(|| panic!("{method} never arrived"))
        .1
        .clone()
}

fn marked(chat: &Chat) -> Value {
    assert_eq!(last(chat, "_notchling/turn_start")["kind"], "compact");
    let ended = last(chat, "_notchling/turn_end");
    assert_eq!(ended["kind"], "compact", "{ended}");
    ended
}

fn compacting(term: &Term, held: &AtomicBool, entered: &Receiver<()>) {
    held.store(true, Ordering::SeqCst);
    term.type_in("/compact\n");
    entered
        .recv_timeout(WAIT)
        .expect("the terminal never asked for a summary");
}

#[test]
fn a_terminal_compaction_is_marked_as_one() {
    let term = Term::start();
    let (_, chat) = term.chat();
    talked(&term, &chat);
    assert!(last(&chat, "_notchling/turn_end").get("kind").is_none());
    term.fake.push(Ok(text_answer("Short summary.")));
    term.type_in("/compact\n");
    ended(&chat, 3);
    let ended = marked(&chat);
    assert_eq!(ended["stopReason"], "end_turn");
    assert_eq!(ended["error"], Value::Null);
    assert_eq!(ended["compacted"], true);
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_compaction_with_nothing_earlier_says_it_compacted_nothing() {
    let term = Term::start();
    let (_, chat) = term.chat();
    term.type_in("/compact\n");
    ended(&chat, 1);
    let ended = marked(&chat);
    assert_eq!(ended["stopReason"], "end_turn");
    assert_eq!(ended["error"], Value::Null);
    assert_eq!(ended["compacted"], false);
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_failed_terminal_compaction_says_why_to_chat() {
    let term = Term::start();
    let (_, chat) = term.chat();
    talked(&term, &chat);
    term.fake.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"no summary today"}}"#,
    )));
    term.type_in("/compact\n");
    ended(&chat, 3);
    let ended = last(&chat, "_notchling/turn_end");
    assert_eq!(ended["stopReason"], "end_turn");
    let why = ended["error"].as_str().unwrap_or_default();
    assert!(why.contains("Couldn't compact the conversation"), "{ended}");
    assert!(why.contains("no summary today"), "{ended}");
    assert_eq!(marked(&chat)["compacted"], false);
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_cancel_that_lands_after_the_summary_is_no_cancel() {
    let armed = Arc::new(AtomicBool::new(false));
    let term = Term::start_over({
        let armed = armed.clone();
        move |inner| Arc::new(Late { inner, armed })
    });
    let (_, chat) = term.chat();
    talked(&term, &chat);
    armed.store(true, Ordering::SeqCst);
    term.fake.push(Ok(text_answer("Short summary.")));
    term.type_in("/compact\n");
    ended(&chat, 3);
    armed.store(false, Ordering::SeqCst);
    assert!(
        term.screen_has("Conversation compacted."),
        "{}",
        term.screen.text()
    );
    told_the_new_context(&term, &chat);
    assert_eq!(last(&chat, "_notchling/turn_end")["stopReason"], "end_turn");
    assert_eq!(last(&chat, "_notchling/turn_end")["compacted"], true);
    assert_eq!(term.leave(), 0);
}

#[test]
fn chat_stops_the_terminals_compaction() {
    let (term, held, entered) = held_term();
    let (id, chat) = term.chat();
    talked(&term, &chat);
    compacting(&term, &held, &entered);
    chat.conn.notify("session/cancel", json!({"sessionId": id}));
    assert!(
        term.screen_has("Couldn't compact the conversation"),
        "{}",
        term.screen.text()
    );
    held.store(false, Ordering::SeqCst);
    ended(&chat, 3);
    let ended = marked(&chat);
    assert_eq!(ended["stopReason"], "cancelled");
    assert_eq!(ended["error"], Value::Null);
    assert_eq!(ended["compacted"], false);
    let mut lines = Vec::new();
    compactions(&term.home.join("sessions"), &mut lines);
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_message_steered_while_compacting_runs_after_it() {
    let (term, held, entered) = held_term();
    let (id, chat) = term.chat();
    talked(&term, &chat);
    compacting(&term, &held, &entered);
    chat.ask(
        "_notchling/steer",
        json!({"sessionId": id, "text": "and the docs"}),
    )
    .unwrap();
    term.fake.push(Ok(text_answer("Short summary.")));
    term.fake.push(Ok(text_answer("Docs too.")));
    held.store(false, Ordering::SeqCst);
    assert!(term.screen_has("Docs too."), "{}", term.screen.text());
    ended(&chat, 4);
    let request = term.fake.requests().pop().unwrap();
    let body: Value = serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
    let messages = body["messages"].as_array().unwrap();
    let head = messages[1]["content"].as_str().unwrap();
    assert!(head.starts_with(HEAD), "{head}");
    assert_eq!(messages.last().unwrap()["content"], "and the docs");
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_chat_that_leaves_while_compacting_hears_the_end_on_return() {
    let (term, held, entered) = held_term();
    let (id, chat) = term.chat();
    talked(&term, &chat);
    held.store(true, Ordering::SeqCst);
    let _pending = chat.call("session/compact", json!({"sessionId": id}));
    entered
        .recv_timeout(WAIT)
        .expect("nothing asked for a summary");
    chat.conn.close();
    let again = Chat::attach(&term.home, &id);
    again.open(&id);
    assert_eq!(again.note("_notchling/turn_start")["kind"], "compact");
    term.fake.push(Ok(text_answer("Short summary.")));
    held.store(false, Ordering::SeqCst);
    ended(&again, 1);
    assert_eq!(marked(&again)["stopReason"], "end_turn");
    told_the_new_context(&term, &again);
    assert_eq!(term.leave(), 0);
}

fn told_the_new_context(term: &Term, chat: &Chat) {
    let mut lines = Vec::new();
    compactions(&term.home.join("sessions"), &mut lines);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let after = lines[0]["after"].as_u64().unwrap();
    assert_eq!(contexts(chat).last(), Some(&(after, 8192)));
}

#[test]
fn chat_compacts_the_terminals_conversation() {
    let term = Term::start();
    let (id, chat) = term.chat();
    talked(&term, &chat);
    term.fake.push(Ok(text_answer("Short summary.")));
    let done = chat
        .ask("session/compact", json!({"sessionId": id}))
        .unwrap();
    assert_eq!(done, json!({"compacted": true}));
    told_the_new_context(&term, &chat);
    term.fake.push(Ok(text_answer("Third answer.")));
    term.type_in("third question\n");
    assert!(term.screen_has("Third answer."), "{}", term.screen.text());
    let last = term.fake.requests().pop().unwrap();
    let body: Value = serde_json::from_slice(last.body.as_ref().unwrap()).unwrap();
    let summary = body["messages"][1]["content"].as_str().unwrap();
    assert!(summary.starts_with(HEAD), "{summary}");
    assert_eq!(term.leave(), 0);
}

#[test]
fn chat_cannot_compact_while_the_terminal_does() {
    let (term, held, entered) = held_term();
    let (id, chat) = term.chat();
    talked(&term, &chat);
    held.store(true, Ordering::SeqCst);
    term.type_in("/compact\n");
    entered
        .recv_timeout(WAIT)
        .expect("the terminal never asked for a summary");
    let refused = chat
        .ask("session/compact", json!({"sessionId": id}))
        .unwrap_err();
    assert!(refused.contains("already being compacted"), "{refused}");
    term.fake.push(Ok(text_answer("Short summary.")));
    held.store(false, Ordering::SeqCst);
    assert!(
        term.screen_has("Conversation compacted."),
        "{}",
        term.screen.text()
    );
    ended(&chat, 3);
    told_the_new_context(&term, &chat);
    assert_eq!(term.leave(), 0);
}

#[test]
fn ctrl_c_stops_a_compaction_from_the_terminal() {
    let (term, held, entered) = held_term();
    let (_, chat) = term.chat();
    talked(&term, &chat);
    held.store(true, Ordering::SeqCst);
    term.type_in("/compact\n");
    entered
        .recv_timeout(WAIT)
        .expect("the terminal never asked for a summary");
    term.ctrl_c.store(true, Ordering::SeqCst);
    assert!(
        term.screen_has("Couldn't compact the conversation"),
        "{}",
        term.screen.text()
    );
    held.store(false, Ordering::SeqCst);
    ended(&chat, 3);
    let mut lines = Vec::new();
    compactions(&term.home.join("sessions"), &mut lines);
    assert!(lines.is_empty(), "{lines:?}");
    term.fake.push(Ok(text_answer("Third answer.")));
    term.type_in("third question\n");
    assert!(term.screen_has("Third answer."), "{}", term.screen.text());
    assert_eq!(term.leave(), 0);
}

#[test]
fn the_terminal_does_not_compact_while_chat_holds_the_turn() {
    let term = Term::start();
    term.fake.push(Ok(text_answer("from chat")));
    let (id, chat) = term.chat();
    let (started, go) = (term.folder.join("started"), term.folder.join("go"));
    term.type_in(&format!(
        "!touch {} && while [ ! -e {} ]; do sleep 0.02; done\n",
        started.display(),
        go.display()
    ));
    wait_for(&started);
    let prompted = chat.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "ping"}],
               "_meta": {"outbox": "o1"}}),
    );
    chat.note("_notchling/accepted");
    term.type_in("/compact\n");
    std::fs::write(&go, "").unwrap();
    let done = prompted
        .recv_timeout(WAIT)
        .expect("chat never answered")
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(
        term.screen_has("Chat is working: use /compact once it ends."),
        "{}",
        term.screen.text()
    );
    assert_eq!(term.leave(), 0);
}
