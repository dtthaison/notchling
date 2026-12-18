use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

fn card(reason: Option<&str>) -> Card {
    Card {
        key: "agent-card-1-0".into(),
        tool: "Bash".into(),
        summary: "git push origin main".into(),
        folder: "/work/project".into(),
        reason: reason.map(str::to_string),
        from_reviewer: false,
        limit: Duration::from_secs(600),
    }
}

#[derive(Default)]
struct Script {
    replies: Mutex<VecDeque<Result<Value, String>>>,
    calls: Mutex<Vec<(String, Value)>>,
    cancel_after: Option<(usize, Arc<AtomicBool>)>,
    pause: Duration,
}

impl Script {
    fn of(replies: Vec<Result<Value, String>>) -> Arc<Script> {
        Arc::new(Script {
            replies: Mutex::new(replies.into()),
            ..Script::default()
        })
    }

    fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().clone()
    }
}

struct Shared(Arc<Script>);

impl CardLink for Shared {
    fn call(&self, op: &str, args: Value, _timeout: Duration) -> Result<Value, String> {
        let count = {
            let mut calls = self.0.calls.lock().unwrap();
            calls.push((op.to_string(), args));
            calls.len()
        };
        if let Some((after, cancel)) = &self.0.cancel_after {
            if count >= *after {
                cancel.store(true, Ordering::SeqCst);
            }
        }
        if !self.0.pause.is_zero() {
            std::thread::sleep(self.0.pause);
        }
        self.0
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(json!({"state": "open"})))
    }
}

fn cards(script: &Arc<Script>) -> DaemonCards {
    DaemonCards::over(Box::new(Shared(script.clone())))
}

fn answered(choice: u64, by: &str) -> Value {
    json!({"state": "answered", "answer": "x", "choice": choice, "by": by})
}

#[test]
fn the_question_names_the_tool_the_call_the_folder_and_the_reason() {
    let text = question(&card(Some("Pushing changes others can see.")));
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("Bash"), "{text}");
    assert_eq!(lines[1], "git push origin main");
    assert!(lines[2].contains("/work/project"), "{text}");
    assert!(
        lines[3].contains("Pushing changes others can see."),
        "{text}"
    );
    assert_eq!(question(&card(None)).lines().count(), 3);
}

#[test]
fn a_reviewer_reason_is_labelled_as_the_reviewer_s() {
    let mut fact = card(Some("Pushes are kept for you."));
    let mut said = fact.clone();
    said.from_reviewer = true;
    let fact_line = question(&fact).lines().last().unwrap().to_string();
    let said_line = question(&said).lines().last().unwrap().to_string();
    assert_ne!(fact_line, said_line);
    assert!(said_line.starts_with("Reviewer says:"), "{said_line}");
    fact.reason = None;
    assert!(!question(&fact).contains("Reviewer"));
}

#[test]
fn the_card_offers_allow_and_deny_and_ends_at_the_deadline() {
    let args = open_args(&card(None), 1_000);
    assert_eq!(args["choices"], json!(choices()));
    assert_eq!(choices().len(), 2);
    assert_eq!(args["key"], "agent-card-1-0");
    assert_eq!(args["wait"], true);
    assert_eq!(args["deadlineMs"], 601_000);
    assert!(args.get("mainMayAnswer").is_none());
}

#[test]
fn only_a_person_picking_allow_allows() {
    assert_eq!(reply_of(&answered(1, "mac")), Ok(Some(Reply::Allow)));
    assert_eq!(reply_of(&answered(1, "phone")), Ok(Some(Reply::Allow)));
    let delivered = json!({"state": "delivered", "answer": "x", "choice": 1, "by": "mac"});
    assert_eq!(reply_of(&delivered), Ok(Some(Reply::Allow)));
    assert_eq!(reply_of(&answered(2, "mac")), Ok(Some(Reply::Deny)));
    assert_eq!(reply_of(&answered(0, "mac")), Ok(Some(Reply::Deny)));
    assert_eq!(reply_of(&answered(1, "main")), Ok(Some(Reply::Deny)));
    assert_eq!(reply_of(&answered(1, "agent")), Ok(Some(Reply::Deny)));
    let no_by = json!({"state": "answered", "answer": "Allow", "choice": 1});
    assert_eq!(reply_of(&no_by), Ok(Some(Reply::Deny)));
    let typed = json!({"state": "answered", "answer": choices()[0], "by": "mac"});
    assert_eq!(reply_of(&typed), Ok(Some(Reply::Deny)));
    assert_eq!(reply_of(&json!({"state": "open"})), Ok(None));
    assert!(reply_of(&json!({})).is_err());
    assert!(reply_of(&json!({"answer": "Allow", "choice": 1})).is_err());
    assert_eq!(
        reply_of(&json!({"state": "expired"})),
        Ok(Some(Reply::Timeout))
    );
    for state in ["dismissed", "withdrawn", "something new"] {
        assert_eq!(
            reply_of(&json!({"state": state})),
            Ok(Some(Reply::Deny)),
            "{state}"
        );
    }
}

#[test]
fn open_sends_the_card_and_returns_its_id() {
    let script = Script::of(vec![Ok(json!({"id": "q-7", "state": "open"}))]);
    assert_eq!(cards(&script).open(&card(None)), Ok("q-7".to_string()));
    let calls = script.calls();
    assert_eq!(calls[0].0, ops::ASK_OPEN);
    assert_eq!(calls[0].1["key"], "agent-card-1-0");
    let script = Script::of(vec![Ok(json!({"state": "open"}))]);
    assert!(cards(&script).open(&card(None)).is_err());
    let script = Script::of(vec![Err("forbidden: no session".into())]);
    assert!(cards(&script).open(&card(None)).is_err());
}

#[test]
fn wait_keeps_asking_while_the_card_is_open() {
    let script = Script::of(vec![
        Ok(json!({"state": "open"})),
        Ok(json!({"state": "open"})),
        Ok(json!({"state": "open"})),
        Ok(answered(1, "phone")),
    ]);
    let cancel = AtomicBool::new(false);
    let reply = cards(&script).wait("q-1", Duration::from_secs(60), &cancel);
    assert_eq!(reply, Ok(Reply::Allow));
    let calls = script.calls();
    assert_eq!(calls.len(), 4);
    for (op, args) in &calls {
        assert_eq!(op, ops::ASK_WAIT);
        assert_eq!(args["id"], "q-1");
        let wait_ms = args["waitMs"].as_i64().unwrap();
        assert!((1..=STEP_MS).contains(&wait_ms), "{wait_ms}");
    }
}

#[test]
fn wait_ends_with_a_timeout_when_no_one_answers() {
    let script = Arc::new(Script {
        pause: Duration::from_millis(5),
        ..Script::default()
    });
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let reply = cards(&script).wait("q-1", Duration::from_millis(40), &cancel);
    assert_eq!(reply, Ok(Reply::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!script.calls().is_empty());
}

#[test]
fn an_expired_card_is_a_timeout() {
    let script = Script::of(vec![Ok(json!({"state": "expired"}))]);
    let cancel = AtomicBool::new(false);
    let reply = cards(&script).wait("q-1", Duration::from_secs(60), &cancel);
    assert_eq!(reply, Ok(Reply::Timeout));
}

#[test]
fn a_cancelled_run_stops_waiting() {
    let cancel = Arc::new(AtomicBool::new(false));
    let script = Arc::new(Script {
        cancel_after: Some((2, cancel.clone())),
        ..Script::default()
    });
    let reply = cards(&script).wait("q-1", Duration::from_secs(60), &cancel);
    assert!(reply.is_err());
    assert_eq!(script.calls().len(), 2);
    let script = Script::of(vec![]);
    let stopped = AtomicBool::new(true);
    assert!(cards(&script)
        .wait("q-1", Duration::from_secs(60), &stopped)
        .is_err());
    assert!(script.calls().is_empty());
}

#[test]
fn a_reply_without_a_state_is_an_error() {
    let script = Script::of(vec![Ok(json!({"answer": "Allow"}))]);
    let cancel = AtomicBool::new(false);
    let reply = cards(&script).wait("q-1", Duration::from_secs(60), &cancel);
    assert!(reply.is_err());
    assert_eq!(script.calls().len(), 1);
}

#[test]
fn a_lost_daemon_while_waiting_is_an_error() {
    let script = Script::of(vec![
        Ok(json!({"state": "open"})),
        Err("Notchling isn't running".into()),
    ]);
    let cancel = AtomicBool::new(false);
    let reply = cards(&script).wait("q-1", Duration::from_secs(60), &cancel);
    assert!(reply.is_err());
}

#[test]
fn withdraw_asks_the_daemon_to_close_the_card() {
    let script = Script::of(vec![Err("Notchling isn't running".into())]);
    cards(&script).withdraw("q-9");
    let calls = script.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, ops::ASK_WITHDRAW);
    assert_eq!(calls[0].1, json!({"id": "q-9"}));
}

#[test]
fn no_daemon_means_no_card() {
    let dir = std::env::temp_dir().join(format!("nl-card-{}", std::process::id()));
    let cards = DaemonCards::over_socket(Some(dir.join("missing.sock")));
    assert!(cards.open(&card(None)).is_err());
    let cancel = AtomicBool::new(false);
    assert!(cards.wait("q-1", Duration::from_secs(5), &cancel).is_err());
}
