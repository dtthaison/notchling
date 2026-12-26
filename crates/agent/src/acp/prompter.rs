use super::out::Out;
use super::wire::kind_of;
use crate::permission::{Answer, Asking, Prompter};
use crate::secrets::Masker;
use crate::tools::bash::{network_mark, wants_network};
use crate::tools::Class;
use notchling_engine::checks::turn_gate::{TurnEnd, TurnVerdict, METHOD as GATE};
use notchling_engine::tools::acp::Connection;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const WAIT: Duration = Duration::from_secs(600);
pub(super) const WAIT_MAX: Duration = Duration::from_secs(86_400);
const POLL: Duration = Duration::from_millis(25);
const DIFF_BYTES: usize = 48 * 1024;
const FIELD_BYTES: usize = 4 * 1024;
const RAW_STRING_BYTES: usize = 2 * 1024;
const RAW_ITEMS: usize = 40;
const RAW_DEPTH: usize = 6;
const MAX_OPTIONS: usize = 20;
const LINE_BUDGET: usize = 900 * 1024;
const SETUP_CALL: &str = "setup";

pub(super) type Gone = Arc<dyn Fn() -> bool + Send + Sync>;

#[cfg(unix)]
pub(super) struct Heard {
    kind: &'static str,
    call: String,
}

#[cfg(unix)]
thread_local! {
    static HEARD: std::cell::RefCell<Option<Heard>> = const { std::cell::RefCell::new(None) };
}

#[cfg(unix)]
pub(super) fn take_heard() -> Option<Heard> {
    HEARD.with(|heard| heard.borrow_mut().take())
}

fn unanswered_by_far_side(value: &Value) -> bool {
    value["_meta"]["notchling"]["unanswered"] == true
}

#[cfg(unix)]
fn hear(kind: &'static str, call: &str, reply: &Reply) {
    if matches!(reply, Reply::Answer(value) if !unanswered_by_far_side(value)) {
        HEARD.with(|heard| {
            *heard.borrow_mut() = Some(Heard {
                kind,
                call: call.to_string(),
            });
        });
    }
}

pub(super) struct AcpPrompter {
    conn: Connection,
    out: Out,
    session: String,
    masker: Masker,
    gone: Gone,
    wait: Duration,
    call: Mutex<String>,
    setup_seq: AtomicU64,
    setup_over: AtomicBool,
}

enum Reply {
    Answer(Value),
    Cancelled,
    TimedOut,
    Closed,
    Failed,
    NeverSent,
}

fn clip_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut at = max;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    format!("{}…", &text[..at])
}

impl AcpPrompter {
    pub(super) fn new(
        conn: Connection,
        out: Out,
        session: &str,
        masker: &Masker,
        gone: Gone,
        wait: Duration,
    ) -> AcpPrompter {
        AcpPrompter {
            conn,
            out,
            session: session.to_string(),
            masker: masker.clone(),
            gone,
            wait: wait.min(WAIT_MAX),
            call: Mutex::new(String::new()),
            setup_seq: AtomicU64::new(0),
            setup_over: AtomicBool::new(false),
        }
    }

    fn call_id(&self) -> Option<String> {
        let call = self.call.lock().unwrap_or_else(|e| e.into_inner());
        (!call.is_empty()).then(|| call.clone())
    }

    fn bounded(&self, text: &str, max: usize) -> String {
        clip_bytes(&self.masker.mask(text), max)
    }

    fn exchange(&self, method: &str, params: Value) -> Reply {
        if (self.gone)() {
            return Reply::NeverSent;
        }
        let (tx, rx) = channel();
        if self.conn.is_closed() {
            return Reply::Closed;
        }
        self.out.request(
            method,
            params,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        let until = Instant::now().checked_add(self.wait);
        loop {
            match rx.recv_timeout(POLL) {
                Ok(Ok(value)) => {
                    return if (self.gone)() {
                        Reply::Cancelled
                    } else {
                        Reply::Answer(value)
                    };
                }
                Ok(Err(_)) => {
                    return if self.conn.is_closed() {
                        Reply::Closed
                    } else {
                        Reply::Failed
                    };
                }
                Err(RecvTimeoutError::Disconnected) => return Reply::Closed,
                Err(RecvTimeoutError::Timeout) => {
                    if (self.gone)() {
                        return Reply::Cancelled;
                    }
                    if until.is_some_and(|until| Instant::now() >= until) {
                        return Reply::TimedOut;
                    }
                }
            }
        }
    }

    fn withdrawn(&self, kind: &str, call: &str, reply: &Reply) {
        let reason = match reply {
            Reply::Cancelled => "cancelled",
            Reply::TimedOut => "timeout",
            Reply::Closed => "closed",
            Reply::Answer(_) | Reply::Failed | Reply::NeverSent => return,
        };
        self.out.notify(
            "_notchling/prompt_withdrawn",
            json!({"sessionId": self.session, "kind": kind, "toolCallId": call, "reason": reason}),
        );
    }

    #[cfg(unix)]
    pub(super) fn overruled(&self, heard: &Heard) {
        self.withdrawn(heard.kind, &heard.call, &Reply::Cancelled);
    }

    fn raw(&self, value: &Value, depth: usize) -> Value {
        match value {
            Value::String(text) => Value::String(self.bounded(text, RAW_STRING_BYTES)),
            Value::Array(items) if depth < RAW_DEPTH => Value::Array(
                items
                    .iter()
                    .take(RAW_ITEMS)
                    .map(|v| self.raw(v, depth + 1))
                    .collect(),
            ),
            Value::Object(map) if depth < RAW_DEPTH => Value::Object(
                map.iter()
                    .take(RAW_ITEMS)
                    .map(|(k, v)| (self.bounded(k, FIELD_BYTES), self.raw(v, depth + 1)))
                    .collect::<Map<_, _>>(),
            ),
            Value::Array(_) | Value::Object(_) => Value::Null,
            other => other.clone(),
        }
    }

    fn diff(&self, class: Class, tool: &str, input: &Value) -> Option<Value> {
        if class != Class::Edit {
            return None;
        }
        let text = |key: &str| {
            input
                .get(key)
                .and_then(Value::as_str)
                .map(|t| self.bounded(t, DIFF_BYTES))
        };
        let (old, new) = match tool {
            "Edit" => (Some(text("old_string")?), text("new_string")?),
            "Write" => (None, text("content")?),
            _ => return None,
        };
        let path = input.get("file_path").and_then(Value::as_str)?;
        Some(json!({
            "type": "diff",
            "path": self.bounded(path, FIELD_BYTES),
            "oldText": old,
            "newText": new,
        }))
    }

    fn call_json(
        &self,
        id: &str,
        tool: &str,
        detail: &str,
        raw: Value,
        diff: Option<Value>,
    ) -> Value {
        let mut call = json!({
            "toolCallId": id,
            "name": tool,
            "title": tool,
            "kind": kind_of(tool),
            "status": "in_progress",
            "rawInput": raw,
            "_meta": {"notchling": {"detail": detail}},
        });
        if let Some(path) = raw_path(&call["rawInput"]) {
            call["locations"] = json!([{"path": path}]);
        }
        if let Some(diff) = diff {
            call["content"] = json!([diff]);
        }
        call
    }

    fn request(&self, id: &str, call: Value, session: bool, always: bool) -> (Answer, bool) {
        let tool = call["name"].as_str().unwrap_or_default().to_string();
        let mut options =
            vec![json!({"optionId": "allow_once", "name": "Allow Once", "kind": "allow_once"})];
        if session {
            options.push(json!({"optionId": "allow_session", "name": "Allow for Session", "kind": "allow_always"}));
        }
        if always {
            options.push(
                json!({"optionId": "allow_always", "name": "Always Allow", "kind": "allow_always"}),
            );
        }
        options.push(json!({"optionId": "reject_once", "name": "Deny", "kind": "reject_once"}));
        let offered: Vec<String> = options
            .iter()
            .filter_map(|o| o["optionId"].as_str().map(str::to_string))
            .collect();
        let mut params = json!({"sessionId": self.session, "toolCall": call, "options": options});
        if params.to_string().len() > LINE_BUDGET {
            if let Some(call) = params["toolCall"].as_object_mut() {
                call.remove("content");
                call.insert("rawInput".into(), json!({"tool": tool}));
            }
        }
        let reply = self.exchange("session/request_permission", params);
        self.withdrawn("permission", id, &reply);
        #[cfg(unix)]
        hear("permission", id, &reply);
        let lost = matches!(
            reply,
            Reply::Cancelled | Reply::TimedOut | Reply::Closed | Reply::NeverSent
        );
        let Reply::Answer(value) = reply else {
            let answer = match reply {
                Reply::TimedOut => Answer::Unanswered,
                _ => Answer::No,
            };
            return (answer, lost);
        };
        if unanswered_by_far_side(&value) {
            return (Answer::Unanswered, false);
        }
        let outcome = &value["outcome"];
        if outcome["outcome"] != "selected" {
            return (Answer::No, false);
        }
        let answer = match outcome["optionId"]
            .as_str()
            .filter(|o| offered.iter().any(|x| x == o))
        {
            Some("allow_once") => Answer::Yes,
            Some("allow_session") => Answer::Session,
            Some("allow_always") => Answer::Always,
            _ => Answer::No,
        };
        (answer, false)
    }

    fn setup_id(&self) -> Option<String> {
        if self.setup_over.load(Ordering::SeqCst) {
            return None;
        }
        let n = self.setup_seq.fetch_add(1, Ordering::SeqCst) + 1;
        Some(format!("{SETUP_CALL}-{n}"))
    }
}

fn raw_path(raw: &Value) -> Option<String> {
    ["file_path", "path"]
        .iter()
        .find_map(|k| raw.get(*k).and_then(Value::as_str))
        .map(str::to_string)
}

impl Prompter for AcpPrompter {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.confirm_with_always(tool, detail, false)
    }

    fn confirm_with_always(&self, tool: &str, detail: &str, always: bool) -> Answer {
        let (id, setup) = match self.call_id() {
            Some(id) => (id, false),
            None => match self.setup_id() {
                Some(id) => (id, true),
                None => return Answer::No,
            },
        };
        let detail = self.bounded(detail, FIELD_BYTES);
        let call = self.call_json(&id, tool, &detail, json!({"detail": detail}), None);
        let (answer, lost) = self.request(&id, call, true, always);
        if setup && lost {
            self.setup_over.store(true, Ordering::SeqCst);
        }
        answer
    }

    fn at_call(&self, call: &str) {
        *self.call.lock().unwrap_or_else(|e| e.into_inner()) = call.to_string();
    }

    fn confirm_call(&self, asking: &Asking) -> Answer {
        let id = self.call_id().unwrap_or_else(|| SETUP_CALL.to_string());
        let detail = self.bounded(asking.detail, FIELD_BYTES);
        let diff = self.diff(asking.class, asking.tool, asking.input);
        let raw = self.raw(asking.input, 0);
        let mut call = self.call_json(&id, asking.tool, &detail, raw, diff);
        if asking.class == Class::Shell && wants_network(asking.input) {
            call["title"] = json!(format!("{}{}", asking.tool, network_mark()));
        }
        if let Some(told) = asking.told {
            let title = call["title"].as_str().unwrap_or(asking.tool);
            call["title"] = json!(format!("{title} [{told}]"));
        }
        self.request(&id, call, asking.session, asking.always).0
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String> {
        let call = self.call_id().unwrap_or_else(|| SETUP_CALL.to_string());
        let params = json!({
            "sessionId": self.session,
            "toolCallId": call,
            "question": self.bounded(question, FIELD_BYTES),
            "options": options
                .iter()
                .take(MAX_OPTIONS)
                .map(|o| self.bounded(o, FIELD_BYTES / 4))
                .collect::<Vec<_>>(),
        });
        let reply = self.exchange("_notchling/ask", params);
        self.withdrawn("ask", &call, &reply);
        #[cfg(unix)]
        hear("ask", &call, &reply);
        let Reply::Answer(value) = reply else {
            return None;
        };
        value
            .get("answer")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string)
    }

    fn turn_gate(&self, end: &TurnEnd) -> Option<TurnVerdict> {
        let params = serde_json::to_value(end).ok()?;
        match self.exchange(GATE, params) {
            Reply::Answer(value) => Some(TurnVerdict::parse(&value)),
            _ => Some(TurnVerdict::Pass),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::tools::acp::{pipe, Handler};

    struct Tap(Mutex<Vec<String>>);

    impl Handler for Tap {
        fn notification(&self, method: &str, _params: &Value) {
            self.0.lock().unwrap().push(method.to_string());
        }

        fn request(&self, _id: &Value, method: &str, _params: &Value) {
            self.0.lock().unwrap().push(method.to_string());
        }

        fn exit(&self, _message: Option<String>) {}
    }

    fn rig(gone: bool) -> (AcpPrompter, Arc<Tap>, Connection) {
        let (agent, client) = pipe::pair();
        let agent_conn = Connection::over(agent.reader, agent.writer, "agent");
        let tap = Arc::new(Tap(Mutex::new(Vec::new())));
        let client_conn = Connection::over(client.reader, client.writer, "client");
        agent_conn.start(Arc::new(Tap(Mutex::new(Vec::new()))));
        client_conn.start(tap.clone());
        let out = Out::over(&agent_conn);
        let prompter = AcpPrompter::new(
            agent_conn,
            out,
            "s1",
            &Masker::none(),
            Arc::new(move || gone),
            Duration::from_secs(5),
        );
        (prompter, tap, client_conn)
    }

    fn settle(tap: &Tap, conn: &Connection) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(200));
        let seen = tap.0.lock().unwrap().clone();
        conn.close();
        seen
    }

    struct Daemon {
        conn: std::sync::OnceLock<Connection>,
        answer: Option<Value>,
    }

    impl Handler for Daemon {
        fn notification(&self, _method: &str, _params: &Value) {}

        fn request(&self, id: &Value, _method: &str, _params: &Value) {
            let Some(conn) = self.conn.get() else {
                return;
            };
            match &self.answer {
                Some(answer) => conn.respond(id, answer.clone()),
                None => conn.respond_error(
                    id,
                    notchling_engine::tools::acp::METHOD_NOT_FOUND,
                    "Not supported",
                ),
            }
        }

        fn exit(&self, _message: Option<String>) {}
    }

    fn gate_with(answer: Option<Value>) -> Option<TurnVerdict> {
        let (agent, client) = pipe::pair();
        let agent_conn = Connection::over(agent.reader, agent.writer, "agent");
        let client_conn = Connection::over(client.reader, client.writer, "client");
        let daemon = Arc::new(Daemon {
            conn: std::sync::OnceLock::new(),
            answer,
        });
        let _ = daemon.conn.set(client_conn.clone());
        agent_conn.start(Arc::new(Tap(Mutex::new(Vec::new()))));
        client_conn.start(daemon);
        let out = Out::over(&agent_conn);
        let prompter = AcpPrompter::new(
            agent_conn,
            out,
            "s1",
            &Masker::none(),
            Arc::new(|| false),
            Duration::from_secs(5),
        );
        let end = TurnEnd {
            provider: notchling_engine::checks::turn_gate::GateTool::Notchling,
            session: "s1".to_string(),
            project: "/work".to_string(),
            changed_files: Vec::new(),
            retry: false,
        };
        let verdict = prompter.turn_gate(&end);
        client_conn.close();
        verdict
    }

    #[test]
    fn a_daemon_that_refuses_the_gate_method_lets_the_turn_end() {
        assert_eq!(gate_with(None), Some(TurnVerdict::Pass));
    }

    #[test]
    fn the_daemon_verdict_comes_back_from_the_gate() {
        let verdict = gate_with(Some(
            json!({"verdict": "fail", "feedback": "Checks failed: test", "attempt": 1, "max": 3}),
        ));
        assert_eq!(
            verdict,
            Some(TurnVerdict::Fail {
                feedback: "Checks failed: test".to_string(),
                attempt: 1,
                max: 3
            })
        );
    }

    #[test]
    fn a_prompt_that_was_never_sent_is_not_withdrawn() {
        let (prompter, tap, client) = rig(true);
        prompter.at_call("c1");
        assert_eq!(prompter.confirm("Write", "a.txt"), Answer::No);
        assert_eq!(prompter.ask("which?", &["a".to_string()]), None);
        assert!(settle(&tap, &client).is_empty());
    }
}
